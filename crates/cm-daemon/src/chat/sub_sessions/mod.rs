//! Sub-sessions: conversations Claude starts itself under the one it works in
//! (`mcp__cm__start_session`), which the daemon runs by the rules the app's `subSession/` had
//! (`docs/daemon-chat/remote.md`, 子對話). Claude asks through the plugin to start one, to
//! message one, to list them, or to switch their model and effort (`switching.rs`, which the
//! person's own model menu asks too). A start is a card in the conversation (`CardAsk::SubSession`)
//! that waits for Start or Skip from any viewer that may answer it, unless the person's own
//! message asked for it (`consent.rs`); the daemon opens the sub-session in a host of its own
//! (which a window of the app may take up as a tab), hands in its brief with the group's shared
//! notes folder named, and tells the parent each time a sub-session ends a turn (`delivery.rs`).
//! What came of a card goes to the bridge in its answer's label, so the card says it after a
//! rebuild too. Conversations are named by their host here: a `/clear` keeps the host.

mod answers;
mod checks;
mod consent;
mod delivery;
mod family;
mod model;
mod outbox;
mod refusal;
mod replies;
mod start;
mod switch_words;
mod switching;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use cm_chat::translate::card_item_id;
use cm_chat::wire::BridgeCommand;
use cm_chat_proto::{
    CardAnswer, ChatAction, ChatCommand, ChatCommandResult, ChatEndReason, ChatEvent,
    ChatEventBody, ItemBody, TurnEndReason,
};
use cm_proto::ApiError;
use cm_proto::chat::desktop::{AppRequestKind, ChatAppRequest};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use self::answers::{Came, answer_card, report_turn};
use self::consent::Consent;
use self::model::{Report, StartRequest, TurnOutcome};
use super::runners::RunnerStatus;
use super::service::{ChatService, Live};

pub(crate) use self::start::is_made_for_sub_session;
pub(crate) use self::switching::{compare, switch_to_own};

/// A start card waiting for the person.
struct Asked {
    /// The bridge's id for the request, which the answer names.
    bridge: String,
    request: StartRequest,
}

/// What the daemon follows of one conversation for its sub-session rules.
#[derive(Default)]
struct Followed {
    /// Claude's last words since the last message: its item, its text, and whether the item
    /// holds only the start of it.
    reply: Option<(String, String, bool)>,
    /// A message went in: a sub-session's brief did.
    has_said: bool,
    /// How it ended was told to its parent already.
    is_end_told: bool,
    /// The group whose notes folder it is to be named to once its plugin is up.
    member_of: Option<String>,
    /// Its last turn's report on the way to its parent. The next one's goes after it: of two
    /// that wait there, the one that came last counts.
    reporting: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct State {
    /// Start cards waiting for the person, by host and card item.
    asked: HashMap<(String, String), Asked>,
    /// Start cards answered here, by host and card item: a later answer hears so.
    decided: HashSet<(String, String)>,
    /// Requests already taken, by host: a resubscription brings every one not answered again.
    taken: HashMap<String, HashSet<String>>,
    consent: Consent,
    /// When starts were asked for in each account.
    starts: HashMap<cm_model::InstanceId, Vec<Instant>>,
    /// When each sub-session was sent its parent's messages lately.
    messaged: HashMap<String, Vec<Instant>>,
    followed: HashMap<String, Followed>,
    /// Waiting deliveries by host, read from its folder the first time.
    outboxes: HashMap<String, delivery::Outbox>,
    /// Each conversation's requests, taken one at a time.
    queues: HashMap<String, mpsc::UnboundedSender<Job>>,
}

/// A request of Claude's, to take in its turn.
enum Job {
    Request {
        id: String,
        kind: AppRequestKind,
        input: Option<Value>,
    },
    /// The person pressed Start on a card.
    Start {
        bridge: String,
        request: StartRequest,
    },
    /// The person pressed Skip on a card.
    Skip { bridge: String },
}

/// Takes `live`'s requests one at a time until the conversation is forgotten.
async fn take_in_turn(
    service: Weak<ChatService>,
    live: Arc<Live>,
    mut jobs: mpsc::UnboundedReceiver<Job>,
) {
    while let Some(job) = jobs.recv().await {
        let Some(service) = service.upgrade() else {
            return;
        };
        let rules = &service.sub_sessions;
        match job {
            Job::Request { id, kind, input } => match kind {
                AppRequestKind::StartSession => start::take(rules, &live, &id, input).await,
                AppRequestKind::Sessions => replies::list(rules, &live, &id).await,
                AppRequestKind::SessionMessage => {
                    replies::message(rules, &live, &id, input.as_ref()).await;
                }
                AppRequestKind::SessionModel => {
                    switching::take(rules, &live, &id, input.as_ref()).await;
                }
                AppRequestKind::Unknown => {}
            },
            Job::Start { bridge, request } => start::start(rules, &live, &bridge, request).await,
            Job::Skip { bridge } => answer_card(&live, &bridge, Came::Skipped).await,
        }
    }
}

/// The service's sub-session rules, for every conversation it runs but a team's.
pub(crate) struct SubSessions {
    service: Weak<ChatService>,
    state: Mutex<State>,
    is_delivering: AtomicBool,
}

impl SubSessions {
    pub(crate) fn new(service: Weak<ChatService>) -> Self {
        Self {
            service,
            state: Mutex::default(),
            is_delivering: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn service(&self) -> Option<Arc<ChatService>> {
        self.service.upgrade()
    }

    /// The runner of `live` is followed from now on: what waits for its conversation is read
    /// back from its host's folder, and every request of Claude's not answered yet is taken.
    pub(crate) async fn watch(&self, live: &Arc<Live>) {
        if !live.is_teams() {
            delivery::load(self, live);
        }
        if let Ok(pending) = live.runner.app_requests().await {
            for request in pending {
                self.request(live, request);
            }
        }
    }

    /// Claude asked the app something about its sub-sessions: taken once, answered apart from
    /// the conversation's own events.
    pub(crate) fn request(&self, live: &Arc<Live>, request: ChatAppRequest) {
        if live.is_teams() {
            if request.kind == AppRequestKind::SessionModel && !request.is_withdrawn {
                let live = Arc::clone(live);
                tokio::spawn(async move { switching::refuse_teams(&live, &request.id).await });
            }
            return;
        }
        let ChatAppRequest {
            id,
            kind,
            input,
            is_withdrawn,
        } = request;
        let mut state = self.lock();
        let host = live.host.id.clone();
        if is_withdrawn {
            state.asked.remove(&(host, card_item_id(&id)));
            return;
        }
        if !state
            .taken
            .entry(host.clone())
            .or_default()
            .insert(id.clone())
        {
            return;
        }
        // A start card may be answered as soon as it shows; its rules decide in their turn.
        if kind == AppRequestKind::StartSession
            && let Some(request) = model::parse_start(input.as_ref())
        {
            let asked = Asked {
                bridge: id.clone(),
                request,
            };
            state.asked.insert((host, card_item_id(&id)), asked);
        }
        self.enqueue(&mut state, live, Job::Request { id, kind, input });
    }

    /// One conversation's requests and answers are carried out in the order they came.
    fn enqueue(&self, state: &mut State, live: &Arc<Live>, job: Job) {
        let queue = state.queues.entry(live.host.id.clone()).or_insert_with(|| {
            let (queue, jobs) = mpsc::unbounded_channel();
            tokio::spawn(take_in_turn(self.service.clone(), Arc::clone(live), jobs));
            queue
        });
        if queue.send(job).is_err() {
            tracing::warn!(host = %live.host.id, "a sub-session request found its queue gone");
        }
    }

    /// What a conversation's events mean for sub-sessions: each message in it, Claude's words,
    /// and each turn's end, which a sub-session's parent hears of.
    pub(crate) fn saw(&self, live: &Arc<Live>, events: &[ChatEvent]) {
        if live.is_teams() {
            return;
        }
        let host = &live.host.id;
        for event in events {
            let (item, is_added) = match &event.body {
                ChatEventBody::ItemAdded { item } => (item, true),
                ChatEventBody::ItemChanged { item } => (item, false),
                _ => continue,
            };
            match &item.body {
                ItemBody::User {
                    text, is_automatic, ..
                } if is_added => {
                    let mut state = self.lock();
                    state
                        .consent
                        .note_prompt(host, text, *is_automatic, Instant::now());
                    let followed = state.followed.entry(host.clone()).or_default();
                    followed.has_said = true;
                    followed.reply = None;
                }
                ItemBody::Assistant {
                    text, text_total, ..
                } if !text.trim().is_empty() => {
                    self.lock().followed.entry(host.clone()).or_default().reply =
                        Some((item.id.clone(), text.clone(), text_total.is_some()));
                }
                ItemBody::TurnEnd { reason, .. } if is_added => {
                    let outcome = match reason {
                        TurnEndReason::Done => TurnOutcome::Answer,
                        TurnEndReason::Stopped => TurnOutcome::Aborted,
                        TurnEndReason::Error => TurnOutcome::Error,
                        TurnEndReason::Unknown => TurnOutcome::Other,
                    };
                    let mut state = self.lock();
                    state.consent.note_turn_end(host);
                    let followed = state.followed.entry(host.clone()).or_default();
                    if let Some(service) = self.service() {
                        let live = Arc::clone(live);
                        let reply = followed.reply.clone();
                        let before = followed.reporting.take();
                        followed.reporting = Some(tokio::spawn(async move {
                            if let Some(before) = before {
                                let _ = before.await;
                            }
                            report_turn(&service.sub_sessions, &live, outcome, reply).await;
                        }));
                    }
                }
                _ => {}
            }
        }
    }

    /// The conversation's status changed: a sub-session that ended before its task went in, or
    /// that can no longer run here, is told to its parent once; one whose plugin came up is
    /// named its group's notes folder.
    pub(crate) fn changed(&self, live: &Arc<Live>, now: &RunnerStatus) {
        if live.is_teams() || now.parent.is_none() {
            return;
        }
        let (member, ended) = {
            let mut state = self.lock();
            let followed = state.followed.entry(live.host.id.clone()).or_default();
            let member = if now.is_linked {
                followed.member_of.take()
            } else {
                None
            };
            let outcome = match now.ended {
                Some(ChatEndReason::Failed) if followed.has_said => Some(TurnOutcome::Plain),
                Some(ChatEndReason::Failed) => Some(TurnOutcome::PlainUnstarted),
                Some(_) if !followed.has_said => Some(TurnOutcome::Unstarted),
                _ => None,
            };
            let ended = outcome.filter(|_| !followed.is_end_told);
            if ended.is_some() {
                followed.is_end_told = true;
            }
            (member, ended)
        };
        if let Some(group) = member {
            let (runner, session) = (Arc::clone(&live.runner), now.chat.session.clone());
            tokio::spawn(async move {
                let named = runner
                    .ask(Box::new(move |_| BridgeCommand::NotesMember {
                        group,
                        session,
                    }))
                    .await;
                if named.is_err() {
                    tracing::info!("a sub-session's notes folder could not be named to it");
                }
            });
        }
        if let Some(outcome) = ended {
            let report = Report {
                id: family::sub_session_id(now),
                title: family::title_of(live, now),
                outcome,
                reply: String::new(),
                switch: None,
            };
            delivery::post_to_parent(self, live, now, report);
        }
    }

    /// The conversation's runner is gone: what waited on its cards goes with it. What waits to
    /// go into it stays in its host's folder for the conversation taken up there again.
    pub(crate) fn forget(&self, host: &str) {
        let mut state = self.lock();
        state.asked.retain(|(of, _), _| of != host);
        state.decided.retain(|(of, _)| of != host);
        state.taken.remove(host);
        state.messaged.remove(host);
        state.followed.remove(host);
        state.outboxes.remove(host);
        state.queues.remove(host);
        state.consent.forget(host);
    }

    /// `chat.command`'s answer to a start card: the rules carry it out. `None` when the card is
    /// none of theirs, for the conversation to answer as any other.
    pub(crate) async fn answer(
        &self,
        live: &Arc<Live>,
        command: &ChatCommand,
    ) -> Option<Result<ChatCommandResult, ApiError>> {
        let ChatAction::Answer {
            card,
            answer: CardAnswer::SubSession { is_started },
        } = &command.action
        else {
            return None;
        };
        let key = (live.host.id.clone(), card.clone());
        let waiting = {
            let mut state = self.lock();
            let waiting = state.asked.remove(&key);
            if waiting.is_none() && !state.decided.contains(&key) {
                return None;
            }
            state.decided.insert(key);
            waiting
        };
        let Some(waiting) = waiting else {
            // Answered here already: as it stands now, as the conversation tells a late answer.
            return Some(match live.runner.item(card.clone()).await {
                Ok(Some(item)) => Ok(ChatCommandResult::AlreadyAnswered { item }),
                Ok(None) | Err(_) => Ok(ChatCommandResult::Done),
            });
        };
        let job = if *is_started {
            Job::Start {
                bridge: waiting.bridge,
                request: waiting.request,
            }
        } else {
            Job::Skip {
                bridge: waiting.bridge,
            }
        };
        self.enqueue(&mut self.lock(), live, job);
        Some(Ok(ChatCommandResult::Done))
    }

    /// Whether a start card waits in the conversation of `host`: nothing goes into it meanwhile.
    fn has_waiting_card(&self, host: &str) -> bool {
        self.lock().asked.keys().any(|(of, _)| of == host)
    }
}
