//! A test's hold on one scripted conversation: the bridge's lines to play, what the engine
//! asked of the world, and what the service asked of the runner.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use cm_chat::conversation::{Fact, Input, Observation};
use cm_proto::chat::{ChatAppRequest, ChatRef};
use serde_json::{Value, json};

use super::runner::{Scripted, lock};
use crate::chat::runners::{LaunchStart, Runner, RunnerEvent};

#[derive(Clone)]
pub struct ScriptedConversation(pub(super) Arc<Scripted>);

impl ScriptedConversation {
    pub(super) fn host(&self) -> String {
        self.0.host.id.clone()
    }

    pub(super) fn runner(&self) -> Arc<dyn Runner> {
        Arc::clone(&self.0) as Arc<dyn Runner>
    }

    /// The session `claude` was to start or take up, and how.
    pub fn started_with(&self) -> Value {
        let config = &self.0.config;
        json!({
            "session": config.start.session(),
            "isResumed": config.start.is_resumed(),
            "isFork": matches!(config.start, LaunchStart::Fork { .. }),
            "mode": config.launch.mode,
            "model": config.launch.model,
            "effort": config.launch.effort,
            "worktree": config.launch.worktree.as_ref().and_then(|worktree| worktree.name.clone()),
            "parent": config.parent,
            "isSubSession": config.is_sub_session,
            "size": config.size.map(|size| [size.cols, size.rows]),
            "env": config.owned.as_ref().map(|owned| owned.env.clone()),
            "readySeconds": config.owned.as_ref().map(|owned| owned.ready_within.as_secs()),
            "leadInstructions": config.owned.as_ref().map(|owned| owned.instructions.clone()),
        })
    }

    /// The lead's server a 駕駛員 conversation was started with.
    pub fn lead_server(&self) -> Option<String> {
        self.own_server()
    }

    /// The server of its own a conversation the daemon runs was started with.
    pub fn own_server(&self) -> Option<String> {
        let owned = self.0.config.owned.as_ref()?;
        Some(owned.server.id().to_owned())
    }

    /// What the engine typed into the terminal, in order: the messages that went in.
    pub fn typed(&self) -> Vec<String> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter_map(|asked| asked["request"].as_str())
            .filter(|request| request.starts_with("Type("))
            .map(str::to_owned)
            .collect()
    }

    /// The images the engine had saved in Linux, by id, in order.
    pub fn saved_images(&self) -> Vec<String> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter_map(|asked| asked["request"].as_str()?.strip_prefix("SaveImage"))
            .filter_map(|asked| asked.split('"').nth(1).map(str::to_owned))
            .collect()
    }

    /// Its terminal shows `count` `[Image #N]` markers.
    pub fn image_markers(&self, count: u32) {
        self.0
            .input(Input::Screen(Observation::ImageMarkers(count)));
    }

    /// The conversation it runs now.
    pub fn chat(&self) -> ChatRef {
        self.0.status.borrow().chat.clone()
    }

    /// The bridge writes `raw`; an answer to a question goes to whoever asked it.
    pub fn line(&self, raw: Value) {
        self.0.lines([raw]);
    }

    pub fn lines(&self, raws: impl IntoIterator<Item = Value>) {
        self.0.lines(raws);
    }

    /// The next lines are told as D's runner tells them (`chat/runner/apply.rs`): where the
    /// conversation stands at once, their events only as the runner is next asked something or
    /// takes more in.
    pub fn status_first(&self) {
        self.0.is_status_first.store(true, Ordering::SeqCst);
    }

    /// The account stops, and `claude` with it.
    pub fn account_stopping(&self) {
        self.0.host.tap.change(|tap| tap.is_account_stopping = true);
        self.0.input(Input::Fact(Fact::AccountStopping));
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: false }));
        self.0.input(Input::Fact(Fact::BridgeExited));
    }

    /// Its `claude` ends by itself.
    pub fn ended(&self) {
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
        self.0.input(Input::Fact(Fact::BridgeExited));
    }

    /// The bridge commands of `kind` the engine sent.
    pub fn sent(&self, kind: &str) -> Vec<Value> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter(|asked| asked["type"] == kind)
            .cloned()
            .collect()
    }

    /// Claude asks the app `kind` (`sessions`, `startSession`, …).
    pub fn app_request(&self, id: &str, kind: Value, is_withdrawn: bool) {
        let request = ChatAppRequest {
            id: id.to_owned(),
            kind: serde_json::from_value(kind)
                .unwrap_or(cm_proto::chat::desktop::AppRequestKind::Unknown),
            input: None,
            is_withdrawn,
        };
        {
            let mut pending = lock(&self.0.requests);
            pending.retain(|kept| kept.id != id);
            if !is_withdrawn {
                pending.push(request.clone());
            }
        }
        let _ = self.0.events.send(RunnerEvent::AppRequest(request));
    }

    /// The bridge answers question `request_id` with `raw`.
    pub fn answer(&self, request_id: &str, mut raw: Value) {
        raw["requestId"] = Value::from(request_id);
        self.0.lines([raw]);
    }

    /// Its `claude` could not get going, as a 駕駛員's runner says once its trust prompt cannot
    /// be answered or its start took too long.
    pub fn claude_stuck(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::NotReady);
    }

    /// Its `claude` asks whether to trust its folder, and cannot be answered.
    pub fn stuck_on_trust(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::TrustPrompt);
    }

    /// Its `claude` asks whether to turn on Code Mode.
    pub fn asks_code_mode(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::CodeMode);
    }

    fn stuck(&self, stuck: crate::chat::handle::ClaudeStuck) {
        let mut engine = lock(&self.0.engine);
        engine.stuck = Some(stuck);
        self.0.refresh(&engine);
    }

    /// A plugin's `claude` stops at the question whether to trust its folder: the conversation
    /// ends, refused with `folder_not_trusted`, as D's runner ends it (`runner::plugin_start`).
    pub fn folder_not_trusted(&self) {
        lock(&self.0.engine).refused = Some(cm_proto::ErrorCode::FolderNotTrusted);
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
    }

    /// The bridge writes `raws` just as the next page of items is read: what comes in while a
    /// viewer's read goes on.
    pub fn lines_at_next_read(&self, raws: impl IntoIterator<Item = Value>) {
        lock(&self.0.at_next_read).extend(raws);
    }

    /// Its `claude` ends before its plugin said `hello`, its terminal showing `words`.
    pub fn claude_refused(&self, words: &str) {
        lock(&self.0.engine).last_words = Some(words.to_owned());
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
    }

    pub fn desktop_changed(&self) {
        let _ = self.0.events.send(RunnerEvent::DesktopChanged);
    }

    /// What the conversation is to say it holds.
    pub fn set_bytes(&self, bytes: usize) {
        self.0.bytes.store(bytes, Ordering::Relaxed);
    }

    pub fn approx_bytes(&self) -> usize {
        self.0.approx()
    }

    /// How many times it was asked to drop its full texts.
    pub fn sheds(&self) -> usize {
        self.0.sheds.load(Ordering::Relaxed)
    }

    pub fn is_closed(&self) -> bool {
        self.0.closed.is_cancelled()
    }
}
