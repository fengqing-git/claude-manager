//! Where granted sessions stand: the one that is open, how it changes, and how the app, its
//! plugin and its record see it.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Duration;

use cm_model::Language;
use cm_model::plain_text::{is_blank, plain_line, quotable_line};
use cm_platform::ProcessIdentity;
use cm_platform::ipc::Cutter;
use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::{RequestSession, SessionChanged, SessionState};
use cm_proto::{
    MAX_GRANT_PEER_DETAIL_CHARS, MAX_GRANT_PEER_LABEL_CHARS, PluginGrant, PluginGrantEnd,
    PluginGrantState, PluginGrants,
};
use cm_store::PluginGrantRow;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use super::clock::Deadline;
pub(super) use super::clock::Now;
use super::endpoint::Endpoint;
use super::{audit, policy};
use crate::app_store::plugin_name;

/// How long the person has to decide.
pub(super) const ASKING: Duration = Duration::from_secs(90);
/// How long the other side has to connect once it is allowed.
pub(super) const WAITING: Duration = Duration::from_secs(30 * 60);
/// The longest a session lasts once it is allowed.
pub(super) const LONGEST: Duration = Duration::from_secs(8 * 60 * 60);
/// How long it goes on without a window of the app, which shows it and can end it: an app that
/// starts again is back by then.
pub(super) const UNSHOWN: Duration = Duration::from_secs(10);
/// How often the person is asked, at most, in any ten minutes.
const QUESTIONS: usize = 10;
const QUESTIONS_WITHIN: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub(super) struct State {
    pub(super) open: Option<Open>,
    /// What still runs of the session that ended last.
    pub(super) leaving: Option<TaskTracker>,
    /// When the person was asked lately, the oldest first.
    asked: VecDeque<Instant>,
    /// The daemon is stopping, so no session starts any more.
    pub(super) is_closed: bool,
}

impl State {
    pub(super) fn open_with(&mut self, id: Uuid) -> Option<&mut Open> {
        self.open.as_mut().filter(|open| open.id == id)
    }

    /// Counts the question the person is about to be asked; `Err` with how many milliseconds
    /// until the next may come.
    pub(super) fn count_question(&mut self, now: Instant) -> Result<(), u64> {
        while self
            .asked
            .front()
            .is_some_and(|asked| now.duration_since(*asked) >= QUESTIONS_WITHIN)
        {
            self.asked.pop_front();
        }
        if self.asked.len() >= QUESTIONS
            && let Some(first) = self.asked.front()
        {
            let wait = (*first + QUESTIONS_WITHIN).saturating_duration_since(now);
            return Err(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX).max(1));
        }
        self.asked.push_back(now);
        Ok(())
    }

    /// As the app sees them.
    pub(super) fn views(&self, language: Language) -> PluginGrants {
        PluginGrants {
            grants: self.open.iter().map(|open| open.view(language)).collect(),
        }
    }
}

/// The plugin a session was granted to, as installed.
#[derive(Debug, Clone)]
pub(crate) struct Plugin {
    /// Its id in the store.
    pub(crate) id: String,
    pub(crate) slug: String,
    /// As its manifest names it, and in other languages.
    pub(crate) name: String,
    pub(crate) names: BTreeMap<String, String>,
}

impl Plugin {
    pub(super) fn name_in(&self, language: Language) -> String {
        plugin_name(&self.names, &self.name, language).to_owned()
    }
}

/// Who it is for, in plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Peer {
    label: String,
    detail: Option<String>,
}

impl Peer {
    pub(super) fn new(asked: &RequestSession) -> Result<Self, ApiError> {
        let line = |name: &str, text: &str, most: usize| {
            if text.chars().count() > most {
                return Err(ApiError::invalid(format!(
                    "{name} has at most {most} characters"
                )));
            }
            Ok(plain_line(text, most))
        };
        let label = line("peerLabel", &asked.peer_label, MAX_GRANT_PEER_LABEL_CHARS)?;
        // The app quotes the name, without any quotation marks of its own.
        if is_blank(&quotable_line(&label, MAX_GRANT_PEER_LABEL_CHARS)) {
            return Err(ApiError::invalid("peerLabel says who the session is for"));
        }
        let detail = asked.peer_detail.as_deref().unwrap_or_default();
        let detail = line("peerDetail", detail, MAX_GRANT_PEER_DETAIL_CHARS)?;
        Ok(Self {
            label,
            detail: Some(detail).filter(|detail| !is_blank(detail)),
        })
    }
}

struct Connection {
    cutter: Cutter,
    /// Whether the daemon welcomed it.
    is_greeted: bool,
}

/// A session that has not ended.
pub(super) struct Open {
    pub(super) id: Uuid,
    pub(super) plugin: Plugin,
    /// The program whose connections alone the endpoint takes.
    pub(super) program: ProcessIdentity,
    peer: Peer,
    pub(super) state: PluginGrantState,
    requested_at: Timestamp,
    allowed_at: Option<Timestamp>,
    started_at: Option<Timestamp>,
    /// When its state ends by itself.
    deadline: Deadline,
    /// Once allowed, when the session does.
    longest: Deadline,
    /// While no window of the app shows it, when that ends it.
    unshown: Option<Deadline>,
    endpoint: Option<Endpoint>,
    connections: HashMap<u64, Connection>,
    /// How many were welcomed in all.
    connected_in_all: u32,
    refused: BTreeMap<String, u32>,
    /// What its record says, as far as it is to be written.
    record: watch::Sender<PluginGrantRow>,
    /// Its name in the record: as the app showed it when the plugin asked.
    recorded_name: String,
}

impl Open {
    /// A session asked for `now`, with its record to follow.
    pub(super) fn asked(
        plugin: Plugin,
        program: ProcessIdentity,
        peer: Peer,
        language: Language,
        now: Now,
    ) -> (Self, watch::Receiver<PluginGrantRow>) {
        let id = Uuid::new_v4();
        let deadline = Deadline::after(ASKING, now);
        let recorded_name = plugin.name_in(language);
        let (record, records) = watch::channel(PluginGrantRow {
            id: id.to_string(),
            plugin_id: plugin.id.clone(),
            slug: plugin.slug.clone(),
            name: recorded_name.clone(),
            peer_label: peer.label.clone(),
            requested_at: now.wall,
            allowed_at: None,
            started_at: None,
            ended: None,
            connections: 0,
            refused: Vec::new(),
        });
        let open = Self {
            id,
            plugin,
            program,
            peer,
            state: PluginGrantState::Asking,
            requested_at: now.wall,
            allowed_at: None,
            started_at: None,
            deadline,
            longest: deadline,
            unshown: None,
            endpoint: None,
            connections: HashMap::new(),
            connected_in_all: 0,
            refused: BTreeMap::new(),
            record,
            recorded_name,
        };
        (open, records)
    }

    /// The person allowed it, and `endpoint` takes its connections.
    pub(super) fn allow(&mut self, endpoint: Endpoint, now: Now) {
        self.state = PluginGrantState::Waiting;
        self.allowed_at = Some(now.wall);
        self.deadline = Deadline::after(WAITING, now);
        self.longest = Deadline::after(LONGEST, now);
        self.endpoint = Some(endpoint);
        self.write();
    }

    /// Whether it is the one its plugin or the app calls `grant`.
    pub(super) fn is(&self, grant: &str) -> bool {
        self.id.to_string() == grant
    }

    /// Who is served through its endpoint, once there is one.
    pub(super) fn tasks(&self) -> Option<TaskTracker> {
        self.endpoint.as_ref().map(Endpoint::tasks)
    }

    /// Whether a window of the app shows it. One the person still decides on waits for the app
    /// to open; one they allowed does not go on unseen.
    pub(super) fn shown(&mut self, is_shown: bool, now: Now) {
        self.unshown = if is_shown || self.state == PluginGrantState::Asking {
            None
        } else {
            self.unshown.or_else(|| Some(Deadline::after(UNSHOWN, now)))
        };
    }

    /// Why it has to end at `now`, when its time is up.
    pub(super) fn overdue(&self, now: Now) -> Option<PluginGrantEnd> {
        if self.unshown.is_some_and(|unshown| unshown.is_past(now)) {
            return Some(PluginGrantEnd::AppClosed);
        }
        self.deadline.is_past(now).then_some(match self.state {
            PluginGrantState::Asking => PluginGrantEnd::Unanswered,
            PluginGrantState::Waiting => PluginGrantEnd::Unused,
            PluginGrantState::Active => PluginGrantEnd::TimeLimit,
        })
    }

    /// When to look at it again, at the latest `pause` from `now`.
    pub(super) fn next_look(&self, pause: Duration, now: Now) -> Instant {
        let next = self.deadline.steady.min(now.steady + pause);
        self.unshown
            .map_or(next, |unshown| next.min(unshown.steady))
    }

    /// When its state ends by itself.
    pub(super) fn until(&self) -> Timestamp {
        self.deadline.wall
    }

    pub(super) fn connections(&self) -> usize {
        self.connections.len()
    }

    pub(super) fn add(&mut self, number: u64, cutter: Cutter) {
        let connection = Connection {
            cutter,
            is_greeted: false,
        };
        self.connections.insert(number, connection);
    }

    /// The daemon welcomed the connection `number`; whether that changed the state, and whether
    /// it is the only one welcomed now.
    pub(super) fn greet(&mut self, number: u64, now: Now) -> Greeted {
        let was_connected = self.is_connected();
        match self.connections.get_mut(&number) {
            Some(connection) if !connection.is_greeted => connection.is_greeted = true,
            _ => return Greeted::default(),
        }
        self.connected_in_all = self.connected_in_all.saturating_add(1);
        let is_first = self.state == PluginGrantState::Waiting;
        if is_first {
            self.state = PluginGrantState::Active;
            self.started_at = Some(now.wall);
            self.deadline = self.longest;
            self.write();
        }
        Greeted {
            is_first,
            is_only: !was_connected,
        }
    }

    /// The connection `number` is over; whether none welcomed is left because of it.
    pub(super) fn remove(&mut self, number: u64) -> bool {
        let was_greeted = self
            .connections
            .remove(&number)
            .is_some_and(|connection| connection.is_greeted);
        was_greeted && !self.is_connected()
    }

    pub(super) fn is_connected(&self) -> bool {
        self.connections.values().any(|each| each.is_greeted)
    }

    pub(super) fn count(&mut self, refusal: &policy::Refusal) {
        let count = self.refused.entry(refusal.method().to_owned()).or_default();
        *count = count.saturating_add(1);
    }

    /// Has the record written as it stands, when it says anything new.
    pub(super) fn write(&self) {
        let row = self.row();
        self.record.send_if_modified(|written| {
            let is_new = *written != row;
            if is_new {
                *written = row;
            }
            is_new
        });
    }

    /// Ends it for `why`: its connections are cut, its endpoint goes, and its record is written
    /// for the last time; answers that record.
    pub(super) fn end(mut self, why: PluginGrantEnd, at: Timestamp) -> PluginGrantRow {
        for connection in self.connections.values() {
            connection.cutter.cut();
        }
        self.endpoint = None;
        let row = PluginGrantRow {
            ended: Some((at, audit::word(why))),
            ..self.row()
        };
        self.record.send_replace(row.clone());
        row
    }

    pub(super) fn row(&self) -> PluginGrantRow {
        let mut refused: Vec<(String, u32)> = self
            .refused
            .iter()
            .map(|(method, count)| (method.clone(), *count))
            .collect();
        refused.sort_by(|(_, a), (_, b)| b.cmp(a));
        PluginGrantRow {
            id: self.id.to_string(),
            plugin_id: self.plugin.id.clone(),
            slug: self.plugin.slug.clone(),
            name: self.recorded_name.clone(),
            peer_label: self.peer.label.clone(),
            requested_at: self.requested_at,
            allowed_at: self.allowed_at,
            started_at: self.started_at,
            ended: None,
            connections: self.connected_in_all,
            refused,
        }
    }

    /// As the app sees it.
    pub(super) fn view(&self, language: Language) -> PluginGrant {
        PluginGrant {
            id: self.id.to_string(),
            plugin: self.plugin.id.clone(),
            slug: self.plugin.slug.clone(),
            name: self.plugin.name_in(language),
            peer_label: self.peer.label.clone(),
            peer_detail: self.peer.detail.clone(),
            state: self.state,
            connected: self.is_connected(),
            requested_at: self.requested_at,
            allowed_at: self.allowed_at,
            started_at: self.started_at,
            until: self.until(),
        }
    }

    /// As its plugin hears of it.
    pub(super) fn told(&self) -> SessionChanged {
        SessionChanged {
            grant: self.id.to_string(),
            state: match self.state {
                PluginGrantState::Asking => SessionState::Asking,
                PluginGrantState::Waiting => SessionState::Waiting,
                PluginGrantState::Active => SessionState::Active,
            },
            until: Some(self.until().to_string()),
            endpoint: self
                .endpoint
                .as_ref()
                .map(|endpoint| endpoint.address().to_owned()),
            reason: None,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Greeted {
    /// The session is in use from now on.
    pub(super) is_first: bool,
    /// Nobody else is connected.
    pub(super) is_only: bool,
}
