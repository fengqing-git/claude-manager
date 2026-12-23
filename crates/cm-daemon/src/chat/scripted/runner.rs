//! One scripted runner: the engine, a clock of real time, and what it asked for.

use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_chat::conversation::{CommandOutcome, Config, Conversation, Effects, Input, Request};
use cm_chat::wire::{BridgeMessage, parse_line};
use cm_proto::ApiError;
use cm_proto::chat::{
    ChatAppRequest, ChatEndReason, ChatEventBody, ChatRef, InstanceId, PermissionModeId, Timestamp,
};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::chat::keys::Remembered;
use crate::chat::runners::{EndedChat, LaunchStart, RunnerConfig, RunnerEvent, RunnerStatus};
use crate::chat_host::Host;

/// Events a subscriber may fall behind by before it is told it lagged.
const SUBSCRIBERS_BEHIND: usize = 1024;

pub(super) struct Engine {
    pub(super) conversation: Conversation,
    line: u64,
    /// What the engine asked of the world, as JSON: bridge commands as their lines.
    pub(super) asked: Vec<Value>,
    chain: Vec<ChatRef>,
    /// What a fork answers to until its plugin names it, as the daemon's runner names it.
    stand_in: Option<ChatRef>,
    ended: Option<ChatEndReason>,
    /// The desktop's commands, which the engine of package B answers once a key.
    pub(super) desktop_keys: Remembered<()>,
    /// A 駕駛員's `claude` a test says could not get going.
    pub(super) stuck: Option<crate::chat::handle::ClaudeStuck>,
    /// What its terminal showed as it ended before `hello`, as a test says.
    pub(super) last_words: Option<String>,
    /// Why its `claude` was refused, as a test says.
    pub(super) refused: Option<cm_proto::ErrorCode>,
}

pub(super) struct Scripted {
    me: Weak<Scripted>,
    pub(super) host: Arc<Host>,
    pub(super) config: RunnerConfig,
    pub(super) engine: Mutex<Engine>,
    pub(super) status: watch::Sender<RunnerStatus>,
    pub(super) events: broadcast::Sender<RunnerEvent>,
    pub(super) closed: CancellationToken,
    pub(super) asks: Mutex<Vec<(String, mpsc::UnboundedSender<BridgeMessage>)>>,
    /// Claude's requests of the app not yet answered or withdrawn.
    pub(super) requests: Mutex<Vec<ChatAppRequest>>,
    pub(super) next_ask: AtomicU64,
    pub(super) bytes: AtomicUsize,
    pub(super) sheds: AtomicUsize,
    /// As D's runner: the person sent something in a plugin's conversation.
    pub(super) is_taken_over: std::sync::atomic::AtomicBool,
    /// Lines the bridge writes just as the next page of items is read, as a test says.
    pub(super) at_next_read: Mutex<Vec<Value>>,
    /// The next lines are told as D's runner tells them, as a test says.
    pub(super) is_status_first: std::sync::atomic::AtomicBool,
    /// Events not given out yet: where the conversation stands was told first.
    held: Mutex<Option<Vec<RunnerEvent>>>,
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Scripted {
    /// Takes `host` as D's runner does (`runner/spawn.rs`), so the host says what it runs.
    pub(super) fn start(host: Arc<Host>, config: RunnerConfig) -> Result<Arc<Self>, ApiError> {
        let is_fork = matches!(config.start, LaunchStart::Fork { .. });
        let chat = ChatRef {
            instance: InstanceId::from(host.instance.as_uuid()),
            session: if is_fork {
                uuid::Uuid::new_v4().to_string()
            } else {
                config.start.session().to_owned()
            },
        };
        match &config.rebuild {
            Some(_) => host.adopt_again(chat.clone())?,
            None => host.adopt(chat.clone())?,
        }
        let (conversation, effects) = Conversation::new(
            Timestamp::now(),
            Config {
                chat: chat.clone(),
                epoch: format!("e{}", uuid::Uuid::new_v4().simple()),
                cwd: host.cwd.clone(),
                title: String::new(),
                // Nothing draws its footer: a mode not named is the CLI's own default.
                mode: Some(config.launch.mode.unwrap_or(PermissionModeId::Default)),
                model: config.launch.model.clone(),
                effort: config.launch.effort.clone(),
                is_resumed: config.start.is_resumed(),
                is_fork,
                request_prefix: "s".to_owned(),
                person: config
                    .owned
                    .as_ref()
                    .map_or_else(Default::default, |owned| owned.person),
                models: Vec::new(),
            },
        );
        let stand_in = is_fork.then(|| chat.clone());
        let status = RunnerStatus {
            host: host.id.clone(),
            is_linked: false,
            stuck: None,
            last_words: None,
            is_compacting: false,
            is_cleared: false,
            chat,
            chain: Vec::new(),
            epoch: conversation.log().epoch().to_owned(),
            status: conversation.snapshot().status,
            title: String::new(),
            cwd: host.cwd.clone(),
            worktree: None,
            parent: config.parent.clone(),
            origin: config.start.origin().map(str::to_owned),
            is_resumed: config.start.is_resumed(),
            is_unseen: false,
            ended: None,
            // As D's runner: a plugin's conversation says so from its start.
            running: crate::chat::runners::LaunchChoice {
                plugin: config.launch.plugin.clone(),
                ..crate::chat::runners::LaunchChoice::default()
            },
            refused: None,
            kept: None,
            tasks: Vec::new(),
            updated_at: Timestamp::now(),
        };
        let scripted = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            host,
            config,
            engine: Mutex::new(Engine {
                conversation,
                line: 0,
                asked: Vec::new(),
                chain: Vec::new(),
                stand_in,
                ended: None,
                desktop_keys: Remembered::default(),
                stuck: None,
                last_words: None,
                refused: None,
            }),
            status: watch::channel(status).0,
            events: broadcast::channel(SUBSCRIBERS_BEHIND).0,
            closed: CancellationToken::new(),
            asks: Mutex::default(),
            requests: Mutex::default(),
            next_ask: AtomicU64::new(1),
            bytes: AtomicUsize::new(0),
            sheds: AtomicUsize::new(0),
            is_taken_over: std::sync::atomic::AtomicBool::new(false),
            at_next_read: Mutex::default(),
            is_status_first: std::sync::atomic::AtomicBool::new(false),
            held: Mutex::default(),
        });
        scripted.take(&mut lock(&scripted.engine), effects, true);
        scripted.watch_host();
        Ok(scripted)
    }

    /// Ends with its host, removed or ended (its account stopped), as D's runner does.
    fn watch_host(&self) {
        let me = self.me.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let Some(scripted) = me.upgrade() else { return };
                if scripted.closed.is_cancelled() {
                    return;
                }
                if !scripted.host.lock().is_live() {
                    scripted.closed.cancel();
                    return;
                }
            }
        });
    }

    pub(super) fn approx(&self) -> usize {
        match self.bytes.load(std::sync::atomic::Ordering::Relaxed) {
            0 => {
                let engine = lock(&self.engine);
                engine.conversation.log().bytes() + engine.conversation.item_count() * 2048
            }
            bytes => bytes,
        }
    }

    /// Lines the bridge wrote, in order; where the conversation stands is told after the last,
    /// or before their events when a test says so (`status_first`).
    pub(super) fn lines(&self, raws: impl IntoIterator<Item = Value>) {
        self.give_held();
        if self
            .is_status_first
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            *lock(&self.held) = Some(Vec::new());
        }
        for raw in raws {
            self.line(&raw, false);
        }
        self.refresh(&lock(&self.engine));
    }

    /// The plugin's launch as it stands, taken over or not.
    pub(super) fn plugin_launch(&self) -> Option<crate::chat::plugin_tier::PluginLaunch> {
        let mut launch = self.config.launch.plugin.clone()?;
        launch.is_taken_over = self.is_taken_over.load(std::sync::atomic::Ordering::SeqCst);
        Some(launch)
    }

    /// See [`crate::chat::runners::Runner::take_from_plugin`].
    pub(super) fn take_from_plugin(&self) {
        if self.config.launch.plugin.is_some() {
            self.is_taken_over
                .store(true, std::sync::atomic::Ordering::SeqCst);
            self.refresh(&lock(&self.engine));
        }
    }

    fn line(&self, raw: &Value, is_told: bool) {
        // As D's runner (`runner::side`): the person's words in a plugin's conversation.
        let event = &raw["event"];
        let is_persons = raw["type"] == "event"
            && event["kind"] == "user"
            && event["text"]
                .as_str()
                .is_some_and(|text| !crate::plugins::said::is_whole_words(text.trim()));
        if is_persons && self.config.launch.plugin.is_some() {
            self.is_taken_over
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(id) = raw.get("requestId").and_then(Value::as_str)
            && let Ok(message) = parse_line(&raw.to_string())
        {
            let mut asks = lock(&self.asks);
            if let Some(at) = asks.iter().position(|(asked, _)| asked == id) {
                if asks[at].1.send(message).is_err() {
                    asks.remove(at);
                }
                return;
            }
        }
        let mut engine = lock(&self.engine);
        engine.line += 1;
        let line = engine.line;
        drop(engine);
        match Input::bridge_line(line, &raw.to_string()) {
            Ok(input) => {
                self.handle(input, is_told);
            }
            Err(error) => tracing::debug!(%error, "a scripted line was refused"),
        }
    }

    pub(super) fn input(&self, input: Input) -> Option<CommandOutcome> {
        self.give_held();
        self.handle(input, true)
    }

    /// The events held back go out, as D's runner gives them out before it answers anything
    /// or takes more in.
    pub(super) fn give_held(&self) {
        let mut held = lock(&self.held);
        for event in held.take().into_iter().flatten() {
            let _ = self.events.send(event);
        }
    }

    fn give(&self, event: RunnerEvent) {
        match lock(&self.held).as_mut() {
            Some(held) => held.push(event),
            None => {
                let _ = self.events.send(event);
            }
        }
    }

    /// Plays what a test said comes in as the next page of items is read.
    pub(super) fn lines_at_read(&self) {
        let due = std::mem::take(&mut *lock(&self.at_next_read));
        if !due.is_empty() {
            self.lines(due);
        }
    }

    fn handle(&self, input: Input, is_told: bool) -> Option<CommandOutcome> {
        let mut engine = lock(&self.engine);
        let mut effects = engine.conversation.handle(Timestamp::now(), input);
        let reply = effects.reply.take();
        self.take(&mut engine, effects, is_told);
        reply
    }

    pub(super) fn take(&self, engine: &mut Engine, effects: Effects, is_told: bool) {
        let chat = engine.conversation.chat().clone();
        if engine
            .stand_in
            .as_ref()
            .is_some_and(|stand_in| *stand_in != chat)
            && let Some(stand_in) = engine.stand_in.take()
        {
            self.host.rename_chat(chat.clone());
            self.give(RunnerEvent::Named {
                stand_in,
                chat: chat.clone(),
            });
        }
        for event in &effects.events {
            if let ChatEventBody::Ended { reason } = event.body {
                engine.ended = Some(reason);
            }
        }
        if !effects.events.is_empty() {
            let events = effects.events.into();
            self.give(RunnerEvent::Events { chat, events });
        }
        for request in effects.requests {
            match request {
                Request::StartTimer { timer, after_ms } => {
                    let me = self.me.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(after_ms)).await;
                        if let Some(scripted) = me.upgrade() {
                            scripted.input(Input::Timer(timer));
                        }
                    });
                }
                Request::Bridge(command) => {
                    if let Ok(line) = command.encode()
                        && let Ok(sent) = serde_json::from_str(&line)
                    {
                        engine.asked.push(sent);
                    }
                }
                other => engine
                    .asked
                    .push(json!({ "request": format!("{other:?}") })),
            }
        }
        if let Some(successor) = effects.successor {
            let previous = std::mem::replace(&mut engine.conversation, *successor);
            engine.chain.push(previous.chat().clone());
            let next = engine.conversation.chat().clone();
            self.host.rename_chat(next.clone());
            self.give(RunnerEvent::Succeeded {
                previous: Arc::new(EndedChat::new(previous)),
                next,
            });
        }
        if is_told {
            self.refresh(engine);
        }
    }

    pub(super) fn refresh(&self, engine: &Engine) {
        let snapshot = engine.conversation.snapshot();
        let mut status = RunnerStatus {
            host: self.host.id.clone(),
            is_linked: engine.conversation.has_hello(),
            stuck: engine.stuck,
            last_words: engine.last_words.clone(),
            is_compacting: engine.conversation.is_compacting(),
            is_cleared: engine.conversation.is_cleared(),
            chat: snapshot.chat,
            chain: engine.chain.clone(),
            epoch: snapshot.epoch,
            status: snapshot.status,
            title: snapshot.title,
            cwd: snapshot.cwd,
            worktree: None,
            parent: self.config.parent.clone(),
            origin: self.config.start.origin().map(str::to_owned),
            is_resumed: self.config.start.is_resumed(),
            is_unseen: engine.conversation.has_unseen_end(),
            ended: engine.ended,
            running: crate::chat::runners::LaunchChoice {
                plugin: self.plugin_launch(),
                ..crate::chat::runners::LaunchChoice::default()
            },
            refused: engine.refused,
            kept: crate::chat::handle::KeptMessages::of(&engine.conversation),
            tasks: engine.conversation.running_tasks(),
            updated_at: Timestamp::now(),
        };
        self.status.send_if_modified(|current| {
            status.updated_at = current.updated_at;
            if *current == status {
                return false;
            }
            // Only the tasks changed: the list entry stays the same, as the real runner's.
            let is_tasks_only = RunnerStatus {
                tasks: current.tasks.clone(),
                ..status.clone()
            } == *current;
            if !is_tasks_only {
                status.updated_at = Timestamp::now();
            }
            *current = status;
            true
        });
    }
}
