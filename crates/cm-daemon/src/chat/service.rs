//! The chat service: which runner runs which conversation (stage2.md, 服務與執行者 and
//! `/clear` 與 session id), and the in-process interface every caller uses. A conversation is
//! live while its host's runner runs it; one `/clear` ended stays readable, and goes ten
//! minutes after its last viewer left; any other is read from its record.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::{ChatListEntry, ChatRef};
use tokio::sync::{Semaphore, broadcast};
use tokio::time::Instant;

use super::archive::Archive;
use super::files::Files;
use super::images::Images;
use super::keys::Remembered;
use super::limit_over::LimitOver;
use super::recovery::RecoveryPolicy;
pub(crate) use super::refusals::{ended, gone, in_use, refused, unknown_chat};
use super::runners::{EndedChat, Runner, Starter, Unavailable};
pub(crate) use super::viewers::Watch;
use super::viewers::Watchers;
use crate::chat_host::{ChatHosts, Host};

/// How long an ended conversation stays readable after its last viewer left.
pub(crate) const ENDED_KEPT: Duration = Duration::from_secs(10 * 60);
/// Beyond this a conversation nobody watches drops its full texts.
pub(crate) const MAX_UNWATCHED_BYTES: usize = 24 * 1024 * 1024;
/// How often runners and ended conversations are looked over.
pub(crate) const TICK: Duration = Duration::from_secs(30);

/// What the service needs of the daemon around it.
pub(crate) struct Surroundings {
    pub(crate) hosts: Arc<ChatHosts>,
    /// Whether an account still exists.
    pub(crate) accounts: Arc<dyn Fn(cm_model::InstanceId) -> bool + Send + Sync>,
    pub(crate) archive: Arc<dyn Archive>,
    pub(crate) engines: Arc<dyn super::engines::Engines>,
}

/// What changed, for `chat.listChanged`, notifications and whatever keeps the computer awake.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChatChange {
    /// A live conversation's entry: at once when it comes to need the person or is unseen no
    /// more, else at most once a second for each conversation.
    Listed(Box<ChatListEntry>),
    /// The conversation is no longer live.
    Gone(ChatRef),
}

/// One runner, and what the service keeps beside it.
pub(crate) struct Live {
    pub(crate) runner: Arc<dyn Runner>,
    pub(crate) host: Arc<Host>,
    pub(crate) asks: Arc<Semaphore>,
    /// A fork goes by a name the runner made until its plugin names its own session: it is not
    /// listed under it, and once named the name only answers that it is another conversation's.
    pub(crate) stand_in: Option<ChatRef>,
}

impl Live {
    /// Whether it runs a team's conversation (`crate::crew`), which no account's list shows.
    pub(crate) fn is_teams(&self) -> bool {
        crate::chat_host::team_owned::is_teams(&self.host.lock().record)
    }

    /// `is_fork`: the conversation the runner starts with is a fork's stand-in.
    pub(crate) fn new(runner: Arc<dyn Runner>, host: Arc<Host>, is_fork: bool) -> Self {
        let stand_in = is_fork.then(|| runner.status().borrow().chat.clone());
        Self {
            runner,
            host,
            asks: Arc::new(Semaphore::new(cm_proto::MAX_ASKS_PER_CHAT)),
            stand_in,
        }
    }

    pub(crate) fn chat(&self) -> ChatRef {
        self.runner.status().borrow().chat.clone()
    }

    /// Whether it is on its way out: its host ending, its `claude` ended by a window and yet to
    /// go, or all over with its runner yet to say so. A tab that says it closes is taken at its
    /// word, but once `is_late` only while a question waits at its bridge, as the removal of its
    /// worktree does: the app may have gone meanwhile.
    pub(super) fn is_leaving(&self, is_late: bool) -> bool {
        let has_ended = self.runner.status().borrow().ended.is_some();
        let is_asked = self.asks.available_permits() < cm_proto::MAX_ASKS_PER_CHAT;
        let host = self.host.lock();
        let is_over = host.is_closed || !host.is_live();
        host.is_leaving()
            || host.is_claude_closing()
            || (!has_ended && is_over)
            || (host.is_tab_closing() && (!is_late || is_asked))
    }

    /// Whether `chat` is a fork's stand-in, not yet its own session.
    pub(crate) fn is_stand_in(&self, chat: &ChatRef) -> bool {
        self.stand_in.as_ref() == Some(chat)
    }
}

enum Slot {
    /// Live in this host's runner; a fork's stand-in still finds it once the fork is named.
    Live(String),
    Ended {
        ended: Arc<EndedChat>,
        next: ChatRef,
        at: Instant,
    },
}

#[derive(Default)]
struct Table {
    hosts: HashMap<String, Arc<Live>>,
    chats: HashMap<ChatRef, Slot>,
}

pub(crate) enum Found {
    Live(Arc<Live>),
    Ended {
        ended: Arc<EndedChat>,
        next: ChatRef,
    },
    /// Not open: only its record is there.
    Closed,
}

pub(crate) struct ChatService {
    pub(crate) surroundings: Surroundings,
    starter: RwLock<Arc<dyn Starter>>,
    table: Mutex<Table>,
    pub(crate) watchers: Arc<Watchers>,
    pub(crate) images: Images,
    pub(super) files: Files,
    pub(crate) starts: tokio::sync::Mutex<HashMap<cm_model::InstanceId, Remembered<ChatRefStart>>>,
    pub(super) to_desktop: Arc<super::claims::ToDesktop>,
    pub(crate) history: super::history::Histories,
    /// What each account's conversations reported of the models and modes they start with.
    pub(crate) known: super::known_controls::KnownControls,
    changes: broadcast::Sender<ChatChange>,
    /// The hidden conversations the person saw, for the crew's notifications alone.
    hidden_seen: broadcast::Sender<ChatRef>,
    /// Conversations whose cards came or changed, for the notice window alone: the list tells
    /// only of the first that waits.
    card_changes: broadcast::Sender<ChatRef>,
    /// Limits that are over, of which no account's readings tell; for the notice window alone.
    limits_over: broadcast::Sender<LimitOver>,
    /// `chat.tasks`, apart from `changes`: only the app's windows hear of them.
    pub(super) task_changes: broadcast::Sender<cm_proto::ChatRunningTasks>,
    /// [`ENDED_KEPT`] and [`TICK`], shorter in tests.
    timing: RwLock<(Duration, Duration)>,
    /// How conversations started from now on are rebuilt, quicker in tests.
    recovery: RwLock<RecoveryPolicy>,
    /// The teams' conversations, which no account's list shows.
    pub(crate) hidden: super::hidden::Hidden,
    /// Claude's own sub-sessions of the conversations it runs.
    pub(crate) sub_sessions: super::sub_sessions::SubSessions,
}

/// What a start answered, kept for its key.
pub(crate) type ChatRefStart = cm_proto::chat::ChatStarted;

impl ChatService {
    pub(crate) fn new(surroundings: Surroundings) -> Arc<Self> {
        let (changes, _) = broadcast::channel(256);
        let (task_changes, _) = broadcast::channel(256);
        let (hidden_seen, _) = broadcast::channel(256);
        let (card_changes, _) = broadcast::channel(256);
        let (limits_over, _) = broadcast::channel(64);
        Arc::new_cyclic(|service| Self {
            sub_sessions: super::sub_sessions::SubSessions::new(service.clone()),
            surroundings,
            starter: RwLock::new(Arc::new(Unavailable)),
            table: Mutex::default(),
            watchers: Arc::default(),
            images: Images::default(),
            files: Files::default(),
            starts: tokio::sync::Mutex::default(),
            to_desktop: Arc::default(),
            history: super::history::Histories::default(),
            known: super::known_controls::KnownControls::default(),
            changes,
            hidden_seen,
            card_changes,
            limits_over,
            task_changes,
            timing: RwLock::new((ENDED_KEPT, TICK)),
            recovery: RwLock::default(),
            hidden: super::hidden::Hidden::default(),
        })
    }

    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn set_recovery(&self, policy: RecoveryPolicy) {
        *self
            .recovery
            .write()
            .unwrap_or_else(PoisonError::into_inner) = policy;
    }

    pub(crate) fn recovery(&self) -> RecoveryPolicy {
        *self.recovery.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// How long an ended conversation is kept, and how often things are looked over.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn set_timing(&self, kept: Duration, tick: Duration) {
        *self.timing.write().unwrap_or_else(PoisonError::into_inner) = (kept, tick);
    }

    pub(crate) fn kept(&self) -> Duration {
        self.timing.read().unwrap_or_else(PoisonError::into_inner).0
    }

    pub(crate) fn tick(&self) -> Duration {
        self.timing.read().unwrap_or_else(PoisonError::into_inner).1
    }

    /// Runners start through `starter` from now on: the daemon's own once it is up, or a
    /// test's.
    pub(crate) fn use_starter(&self, starter: Arc<dyn Starter>) {
        *self.starter.write().unwrap_or_else(PoisonError::into_inner) = starter;
    }

    pub(crate) fn starter(&self) -> Arc<dyn Starter> {
        Arc::clone(&self.starter.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Every change from now on.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.changes.subscribe()
    }

    /// Every hidden conversation the person sees from now on, live or not.
    pub(crate) fn subscribe_hidden_seen(&self) -> broadcast::Receiver<ChatRef> {
        self.hidden_seen.subscribe()
    }

    /// The live conversation that runs `session` in the account.
    pub(crate) fn live_session(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Option<Arc<Live>> {
        let chat = ChatRef {
            instance: cm_proto::chat::InstanceId::from(instance.as_uuid()),
            session: session.to_owned(),
        };
        match self.find(&self.resolve(&chat)) {
            Found::Live(live) => Some(live),
            Found::Ended { .. } | Found::Closed => None,
        }
    }

    /// Tells subscribers, except of a team's conversations: no account's list shows those.
    pub(crate) fn tell(&self, change: ChatChange) {
        let chat = match &change {
            ChatChange::Listed(entry) => &entry.chat,
            ChatChange::Gone(chat) => chat,
        };
        if self.hidden.is_hidden(&chat.session) {
            return;
        }
        let _ = self.changes.send(change);
    }

    pub(super) fn tell_hidden_seen(&self, chat: ChatRef) {
        let _ = self.hidden_seen.send(chat);
    }

    /// Every conversation whose cards come or change from now on, but a team's.
    pub(crate) fn subscribe_cards(&self) -> broadcast::Receiver<ChatRef> {
        self.card_changes.subscribe()
    }

    pub(super) fn tell_cards(&self, chat: &ChatRef) {
        if !self.hidden.is_hidden(&chat.session) {
            let _ = self.card_changes.send(chat.clone());
        }
    }

    /// Every used-up limit of a second sign-in that is over from now on, by each conversation
    /// that kept messages for it.
    pub(crate) fn subscribe_limits_over(&self) -> broadcast::Receiver<LimitOver> {
        self.limits_over.subscribe()
    }

    pub(super) fn tell_limit_over(&self, over: LimitOver) {
        if !self.hidden.is_hidden(&over.entry.chat.session) {
            let _ = self.limits_over.send(over);
        }
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        lock(&self.table)
    }

    pub(crate) fn find(&self, chat: &ChatRef) -> Found {
        let table = self.table();
        match table.chats.get(chat) {
            Some(Slot::Live(host)) => table
                .hosts
                .get(host)
                .map_or(Found::Closed, |live| Found::Live(Arc::clone(live))),
            Some(Slot::Ended { ended, next, .. }) => Found::Ended {
                ended: Arc::clone(ended),
                next: next.clone(),
            },
            None => Found::Closed,
        }
    }

    /// The live conversation `chat`, for a command. One a tab runs on the app's own engine
    /// takes none from here: it is in use there. One whose host is on its way out takes none
    /// either, as what it took would go with it; a tab that only closes still asks through it
    /// for its worktree's removal.
    pub(crate) fn live(&self, chat: &ChatRef) -> Result<Arc<Live>, ApiError> {
        match self.find(chat) {
            Found::Live(live) if live.host.lock().is_leaving() => Err(ended()),
            Found::Live(live) => Ok(live),
            Found::Ended { .. } => Err(ended()),
            Found::Closed if self.runs_on_app(chat) => Err(in_use()),
            Found::Closed => Err(unknown_chat()),
        }
    }

    /// Whether a tab on the app's own engine runs `chat`'s session now, under whichever account:
    /// the daemon only reads its record.
    pub(crate) fn runs_on_app(&self, chat: &ChatRef) -> bool {
        self.surroundings.hosts.app_runs(&chat.session).is_some()
    }

    /// The name the service knows `chat` by: itself, else the same session under the account
    /// that holds it here, live before ended. A folder shared with several accounts lists one
    /// conversation under each of them, and a phone may ask for it under any.
    pub(crate) fn resolve(&self, chat: &ChatRef) -> ChatRef {
        let table = self.table();
        if table.chats.contains_key(chat) {
            return chat.clone();
        }
        let mut same = table
            .chats
            .iter()
            .filter(|(known, _)| known.session == chat.session);
        let live = same.clone().find(|(_, slot)| matches!(slot, Slot::Live(_)));
        live.or_else(|| same.next())
            .map_or_else(|| chat.clone(), |(known, _)| known.clone())
    }

    pub(crate) fn lives(&self) -> Vec<Arc<Live>> {
        self.table().hosts.values().cloned().collect()
    }

    pub(crate) fn runs_in(&self, host: &str) -> bool {
        self.table().hosts.contains_key(host)
    }

    /// Whether a window of this computer's app (a tab, or the list's preview) watches `chat`.
    pub(crate) fn is_on_desktop(&self, chat: &ChatRef) -> bool {
        self.watchers.is_on_desktop(chat)
    }

    pub(crate) fn add(&self, live: Arc<Live>) {
        let chat = live.chat();
        let mut table = self.table();
        table.chats.insert(chat, Slot::Live(live.host.id.clone()));
        table.hosts.insert(live.host.id.clone(), live);
    }

    /// The runner's conversation is `chat` now (a fork named, or a `/clear` successor): it is
    /// found under it. The names it had stay found until they ended or the runner did.
    pub(crate) fn renamed(&self, host: &str, chat: &ChatRef) {
        let mut table = self.table();
        if table.hosts.contains_key(host) && !table.chats.contains_key(chat) {
            table
                .chats
                .insert(chat.clone(), Slot::Live(host.to_owned()));
        }
    }

    /// `/clear`: `previous` is readable until nobody watched it for [`ENDED_KEPT`].
    pub(crate) fn succeeded(&self, host: &str, previous: Arc<EndedChat>, next: ChatRef) {
        let chat = previous.chat().clone();
        let mut table = self.table();
        table.chats.insert(
            chat,
            Slot::Ended {
                ended: previous,
                next: next.clone(),
                at: Instant::now(),
            },
        );
        table.chats.insert(next, Slot::Live(host.to_owned()));
    }

    /// The runner's task ended: its conversations are no longer live.
    pub(crate) fn finished(&self, host: &str) -> Vec<ChatRef> {
        let mut table = self.table();
        table.hosts.remove(host);
        let gone: Vec<ChatRef> = table
            .chats
            .iter()
            .filter(|(_, slot)| matches!(slot, Slot::Live(of) if of == host))
            .map(|(chat, _)| chat.clone())
            .collect();
        for chat in &gone {
            table.chats.remove(chat);
            self.watchers.forget(chat);
        }
        gone
    }

    /// Ended conversations nobody watched for [`ENDED_KEPT`] go, and so do files left half
    /// added.
    pub(crate) fn sweep(&self, now: Instant) {
        self.files.sweep(now);
        let kept = self.kept();
        let mut table = self.table();
        let stale: Vec<ChatRef> = table
            .chats
            .iter()
            .filter_map(|(chat, slot)| match slot {
                Slot::Ended { at, .. } => self
                    .watchers
                    .unwatched_since(chat, *at)
                    .filter(|since| now.saturating_duration_since(*since) >= kept)
                    .map(|_| chat.clone()),
                Slot::Live(_) => None,
            })
            .collect();
        for chat in stale {
            table.chats.remove(&chat);
            self.watchers.forget(&chat);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; whole after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
