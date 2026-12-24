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
use self::model::{StartRequest, TurnOutcome};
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
    /// Claude's last words since the last message, once they are whole: its item, its text, and
    /// whether the item holds only the start of it.
    reply: Option<(String, String, bool)>,
    /// A message went in, here or before it was taken up again: a sub-session's brief did.
    has_said: bool,
    /// How it ended was told to its parent already.
    is_end_told: bool,
    /// The group whose notes folder it is to be named to once its plugin is up.
    member_of: Option<String>,
    /// The last report of it on the way to its parent. The next one goes after it: of two that
    /// wait there, the one that came last counts.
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
    /// Waiting deliveries by host, read back the first time (`delivery::load`).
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
    /// Held over a change of what waits for a conversation and its writing to disk, so that the
    /// newest list is the last one written. Taken before `state`.
    keeping: Mutex<()>,
    is_delivering: AtomicBool,
}

impl SubSessions {
    pub(crate) fn new(service: Weak<ChatService>) -> Self {
        Self {
            service,
            state: Mutex::default(),
            keeping: Mutex::default(),
            is_delivering: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One change of what waits at a time, until it is on disk.
    fn keep_in_turn(&self) -> MutexGuard<'_, ()> {
        self.keeping.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn service(&self) -> Option<Arc<ChatService>> {
        self.service.upgrade()
    }

    /// The runner of `live` is followed from now on: what waits for its conversation is read
    /// back, and every request of Claude's not answered yet is taken.
    pub(crate) async fn watch(&self, live: &Arc<Live>) {
        if !live.is_teams() {
            // As it was first started: a rebuild may take up a session nothing was said in.
            let is_resumed = live.runner.status().borrow().is_resumed;
            self.lock()
                .followed
                .entry(live.host.id.clone())
                .or_insert_with(|| Followed {
                    has_said: is_resumed,
                    ..Followed::default()
                });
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
            if !request.is_withdrawn {
                let live = Arc::clone(live);
                tokio::spawn(async move { replies::refuse_crews(&live, &request).await });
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
    /// and each turn's end and its own, which a sub-session's parent hears of.
    pub(crate) fn saw(&self, live: &Arc<Live>, events: &[ChatEvent]) {
        if live.is_teams() {
            return;
        }
        let host = &live.host.id;
        for event in events {
            let (item, is_added) = match &event.body {
                ChatEventBody::ItemAdded { item } => (item, true),
                ChatEventBody::ItemChanged { item } => (item, false),
                // The log's last word: the status may have told it before the last turn's end came.
                ChatEventBody::Ended { reason } => {
                    let mut state = self.lock();
                    let followed = state.followed.entry(host.clone()).or_default();
                    self.tell_end(followed, live, *reason);
                    continue;
                }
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
                    text,
                    text_total,
                    is_streaming: false,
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
                    self.tell_parent(followed, live, outcome);
                }
                _ => {}
            }
        }
    }

    /// The conversation's status changed: a sub-session's end is told to its parent, unless its
    /// events came first and said so; one whose plugin came up is named its group's notes folder.
    pub(crate) fn changed(&self, live: &Arc<Live>, now: &RunnerStatus) {
        if live.is_teams() || now.parent.is_none() {
            return;
        }
        let member = {
            let mut state = self.lock();
            let followed = state.followed.entry(live.host.id.clone()).or_default();
            if let Some(reason) = now.ended
                && !followed.is_end_told
            {
                self.tell_end(followed, live, reason);
            }
            if now.is_linked {
                followed.member_of.take()
            } else {
                None
            }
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
    }

    /// Tells the parent that `live` ended before its task went in, or that it can no longer run
    /// here. Any other end is no news after its last turn's.
    fn tell_end(&self, followed: &mut Followed, live: &Arc<Live>, reason: ChatEndReason) {
        let outcome = match reason {
            ChatEndReason::Failed if followed.has_said => TurnOutcome::Plain,
            ChatEndReason::Failed => TurnOutcome::PlainUnstarted,
            _ if !followed.has_said => TurnOutcome::Unstarted,
            _ => return,
        };
        followed.is_end_told = true;
        self.tell_parent(followed, live, outcome);
    }

    /// Reports `outcome` to the parent of `live` with Claude's last words, once what is on its
    /// way there already has arrived.
    fn tell_parent(&self, followed: &mut Followed, live: &Arc<Live>, outcome: TurnOutcome) {
        let Some(service) = self.service() else {
            return;
        };
        let live = Arc::clone(live);
        let reply = followed.reply.clone();
        let before = followed.reporting.take();
        followed.reporting = Some(tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let rules = &service.sub_sessions;
            let is_broken = matches!(outcome, TurnOutcome::Plain | TurnOutcome::PlainUnstarted);
            // Let go of meanwhile, the conversation may run again in another host.
            if is_broken && !rules.lock().followed.contains_key(&live.host.id) {
                return;
            }
            report_turn(rules, &live, outcome, reply).await;
        }));
    }

    /// The conversation's runner is gone: what waited on its cards goes with it. What waits to
    /// go into it stays kept under its session, for the conversation taken up again.
    pub(crate) fn forget(&self, host: &str) {
        let _turn = self.keep_in_turn();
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

/// On scripted runners that no monitor follows: what is seen of a sub-session, and in which
/// order, is the test's to say.
#[cfg(all(test, feature = "fake", unix))]
mod tests {
    use std::time::Duration;

    use cm_chat_proto::OpenChat;
    use cm_model::{InstanceId, Preferences};
    use cm_proto::ChatRecord;
    use serde_json::json;
    use tokio::sync::{broadcast, watch};

    use super::model::Report;
    use super::outbox::Parcel;
    use super::*;
    use crate::chat::engines::testing::Memory;
    use crate::chat::recovery::Breakage;
    use crate::chat::runner::config::Rebuild;
    use crate::chat::runners::{LaunchChoice, LaunchStart, RunnerConfig, RunnerEvent, Starter};
    use crate::chat::{DaemonArchive, Surroundings};
    use crate::chat_host::{ChatHosts, Host};
    use crate::events::EventBus;
    use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

    const PARENT: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const CHILD: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    /// A conversation, and what its runner says of it.
    struct Chat {
        live: Arc<Live>,
        script: ScriptedConversation,
        events: broadcast::Receiver<RunnerEvent>,
    }

    impl Chat {
        /// The events that came since this was asked last.
        fn new_events(&mut self) -> Vec<ChatEvent> {
            let mut new = Vec::new();
            while let Ok(event) = self.events.try_recv() {
                if let RunnerEvent::Events { events, .. } = event {
                    new.extend_from_slice(&events);
                }
            }
            new
        }

        /// A whole turn that ends with `reply`, which is streamed in two pieces.
        fn takes_a_turn(&mut self, reply: &str) -> Vec<ChatEvent> {
            let (start, rest) = reply.split_at(2);
            let piece =
                |text: &str| json!({"kind": "text", "turn": "t1", "block": "b1", "text": text});
            let events = [
                json!({"kind": "turn_start", "turn": "t1"}),
                json!({"kind": "user", "text": "Go on", "origin": "composer", "images": 0}),
                piece(start),
                piece(rest),
                json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}),
            ];
            self.script
                .lines(events.map(|event| json!({"type": "event", "event": event})));
            self.new_events()
        }

        /// Its `claude` ends with an error.
        fn breaks(&mut self) -> Vec<ChatEvent> {
            self.script.ended();
            self.new_events()
        }

        /// Its `claude` ends with its account.
        fn closes(&mut self) -> Vec<ChatEvent> {
            self.script.account_stopping();
            self.new_events()
        }

        fn status(&self) -> RunnerStatus {
            self.live.runner.status().borrow().clone()
        }
    }

    struct Lab {
        _dir: tempfile::TempDir,
        service: Arc<ChatService>,
        runners: ScriptedRunners,
        account: InstanceId,
    }

    impl Lab {
        /// The parent is open; its plugin never says `hello`, so what it is told waits.
        async fn new() -> Self {
            let dir = tempfile::tempdir().expect("a folder");
            let (_, preferences) = watch::channel(Preferences::default());
            let hosts = ChatHosts::new(
                &dir.path().join("data"),
                &dir.path().join("run"),
                EventBus::new(),
                preferences,
                Duration::from_secs(60),
            );
            let service = ChatService::new(Surroundings {
                hosts,
                accounts: Arc::new(|_| true),
                archive: Arc::new(DaemonArchive::default()),
                engines: Arc::new(Memory::default()),
            });
            let lab = Self {
                _dir: dir,
                service,
                runners: ScriptedRunners::default(),
                account: InstanceId::generate(),
            };
            lab.open(started(PARENT), None).await;
            lab
        }

        async fn open(&self, start: LaunchStart, parent: Option<&str>) -> Chat {
            let hosts = &self.service.surroundings.hosts;
            let (cwd, version) = ("/work/app".to_owned(), "1.0.0".to_owned());
            let made = hosts.create(self.account, cwd, ChatRecord(json!({})), version);
            let id = made.await.expect("a host").id;
            let host = hosts.get(&id, |_| true).await.expect("the host");
            let mut config = RunnerConfig::new(start, LaunchChoice::default());
            config.parent = parent.map(str::to_owned);
            self.run(host, config).await
        }

        /// It runs in `host`, and is followed from there as its monitor does.
        async fn run(&self, host: Arc<Host>, config: RunnerConfig) -> Chat {
            let id = host.id.clone();
            let runner = self.runners.start(Arc::clone(&host), config);
            let live = Arc::new(Live::new(runner.expect("a runner"), host, false));
            self.service.add(Arc::clone(&live));
            let open = OpenChat {
                chat: live.chat(),
                epoch: None,
                after: None,
            };
            let opened = live.runner.open(open).await.expect("it runs");
            self.rules().watch(&live).await;
            Chat {
                live,
                script: self.runners.conversation(&id).expect("its script"),
                events: opened.events,
            }
        }

        async fn child(&self) -> Chat {
            let child = self.open(started(CHILD), Some(PARENT)).await;
            child.script.lines(ready_and_hello());
            child
        }

        /// The sub-session, taken up again from the list.
        async fn child_again(&self) -> Chat {
            let child = self.open(resumed(CHILD), Some(PARENT)).await;
            child.script.lines(ready_and_hello());
            child
        }

        /// `child` broke and runs again in its host, on the session its `claude` had made.
        async fn rebuilt(&self, child: &Chat) -> Chat {
            let mut config = RunnerConfig::new(resumed(CHILD), LaunchChoice::default());
            config.parent = Some(PARENT.to_owned());
            config.rebuild = Some(Rebuild {
                cause: Breakage::ClaudeEnded,
                delay: Duration::ZERO,
                stand_in: None,
                was_answering: false,
                is_given_up: false,
            });
            self.run(Arc::clone(&child.live.host), config).await
        }

        fn rules(&self) -> &SubSessions {
            &self.service.sub_sessions
        }

        fn on_its_way(&self, child: &Chat) -> Option<JoinHandle<()>> {
            let mut state = self.rules().lock();
            state
                .followed
                .get_mut(&child.live.host.id)?
                .reporting
                .take()
        }

        fn parent(&self) -> Arc<Live> {
            let parent = self.service.live_session(self.account, PARENT);
            parent.expect("the parent")
        }

        /// What waits for the parent.
        fn waiting(&self) -> Vec<Parcel> {
            let parent = self.parent().host.id.clone();
            let state = self.rules().lock();
            let outbox = state.outboxes.get(&parent);
            outbox.map_or_else(Vec::new, |outbox| outbox.parcels.clone())
        }

        /// What the parent is to hear, once all that is on its way there has arrived.
        async fn told(&self, child: &Chat) -> Vec<(TurnOutcome, String)> {
            if let Some(on_its_way) = self.on_its_way(child) {
                on_its_way.await.expect("it arrives");
            }
            let waiting = self.waiting().into_iter();
            waiting
                .filter_map(|parcel| match parcel {
                    Parcel::Report { report } => Some((report.outcome, report.reply)),
                    Parcel::Message { .. } => None,
                })
                .collect()
        }
    }

    fn started(session: &str) -> LaunchStart {
        LaunchStart::New {
            session: session.to_owned(),
        }
    }

    fn resumed(session: &str) -> LaunchStart {
        LaunchStart::Resume {
            session: session.to_owned(),
        }
    }

    fn only(outcome: TurnOutcome, reply: &str) -> [(TurnOutcome, String); 1] {
        [(outcome, reply.to_owned())]
    }

    /// Reports that come together, while those of the turn before are taken off as delivered.
    #[tokio::test]
    async fn what_a_restart_reads_back_is_what_waited_however_many_changed_it_at_once() {
        let lab = Lab::new().await;
        let (rules, parent) = (lab.rules(), lab.parent());
        let runtime = tokio::runtime::Handle::current();
        for turn in 0..20 {
            let delivered = lab.waiting();
            std::thread::scope(|scope| {
                for id in 0..4 {
                    let report = Report {
                        id: format!("child {id}"),
                        title: "Fix the login".to_owned(),
                        outcome: TurnOutcome::Answer,
                        reply: format!("Turn {turn} is done."),
                        switch: None,
                    };
                    let (parent, runtime) = (&parent, &runtime);
                    scope.spawn(move || {
                        let _entered = runtime.enter();
                        assert!(delivery::post(rules, parent, Parcel::Report { report }));
                    });
                }
                scope.spawn(|| {
                    delivery::change(rules, &parent, |parcels| {
                        parcels.retain(|parcel| !delivered.contains(parcel));
                        true
                    })
                });
            });
            let waiting = lab.waiting();
            assert_eq!(waiting.len(), 4, "{waiting:?}");
            rules.forget(&parent.host.id);
            assert!(lab.waiting().is_empty());
            delivery::load(rules, &parent);
            assert_eq!(lab.waiting(), waiting, "turn {turn}");
        }
    }

    #[tokio::test]
    async fn that_it_broke_is_told_after_the_turn_still_on_its_way() {
        let lab = Lab::new().await;
        let mut child = lab.child().await;
        let turn = child.takes_a_turn("Done.");
        lab.rules().saw(&child.live, &turn);
        child.breaks();
        lab.rules().changed(&child.live, &child.status());
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Plain, "Done."));
    }

    /// The status goes ahead of the events that led to it: any number of them may be seen by then.
    #[tokio::test]
    async fn a_turn_seen_to_end_only_after_it_broke_does_not_hide_that() {
        for seen in 0.. {
            let lab = Lab::new().await;
            let mut child = lab.child().await;
            let mut events = child.takes_a_turn("Done.");
            events.extend(child.breaks());
            let Some((before, after)) = events.split_at_checked(seen) else {
                break;
            };
            lab.rules().saw(&child.live, before);
            lab.rules().changed(&child.live, &child.status());
            for (_, reply) in lab.told(&child).await {
                assert!(
                    ["", "Done."].contains(&reply.as_str()),
                    "half of it: {reply}"
                );
            }
            lab.rules().saw(&child.live, after);
            let told = lab.told(&child).await;
            assert_eq!(
                told,
                only(TurnOutcome::Plain, "Done."),
                "{seen} seen before"
            );
        }
    }

    #[tokio::test]
    async fn one_let_go_of_is_told_by_its_turns_alone_also_once_it_is_open_again() {
        let lab = Lab::new().await;
        let mut child = lab.child().await;
        let mut events = child.takes_a_turn("Done.");
        events.extend(child.breaks());
        lab.rules().saw(&child.live, &events);
        let on_its_way = lab.on_its_way(&child).expect("its end");
        lab.rules().forget(&child.live.host.id);
        on_its_way.await.expect("it arrives");
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Answer, "Done."));

        let mut again = lab.child().await;
        let turn = again.takes_a_turn("More.");
        lab.rules().saw(&again.live, &turn);
        assert_eq!(lab.told(&again).await, only(TurnOutcome::Answer, "More."));
    }

    /// Its end may be seen before any change of its status.
    #[tokio::test]
    async fn one_taken_up_again_and_closed_without_a_word_is_no_news() {
        let lab = Lab::new().await;
        let mut child = lab.child_again().await;
        let end = child.closes();
        lab.rules().saw(&child.live, &end);
        lab.rules().changed(&child.live, &child.status());
        assert!(lab.told(&child).await.is_empty());
    }

    #[tokio::test]
    async fn one_taken_up_again_that_breaks_without_a_word_had_worked_on_its_task() {
        let lab = Lab::new().await;
        let mut child = lab.child_again().await;
        let end = child.breaks();
        lab.rules().saw(&child.live, &end);
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Plain, ""));
    }

    #[tokio::test]
    async fn one_rebuilt_before_its_task_went_in_did_not_work_on_it() {
        let lab = Lab::new().await;
        let child = lab.child().await;
        let mut rebuilt = lab.rebuilt(&child).await;
        lab.rules().changed(&rebuilt.live, &rebuilt.status());
        let end = rebuilt.closes();
        lab.rules().saw(&rebuilt.live, &end);
        assert_eq!(lab.told(&rebuilt).await, only(TurnOutcome::Unstarted, ""));
    }
}
