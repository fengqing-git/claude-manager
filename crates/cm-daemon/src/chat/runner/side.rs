//! What the runner itself takes from the bridge's lines before the engine gets each: answers to
//! the service's questions, Claude's requests of the app (which the engine leaves alone), the
//! session's title and its worktree, and whether its file exists yet. Every line still goes to
//! the engine, numbered as the log numbers it.

use cm_chat::conversation::{Fact, Input};
use cm_chat::wire::{
    AppRequestKind, BridgeCommand, BridgeEvent, BridgeMessage, HistoryMessage, RequestKind, View,
    WorktreeMessage, parse_line,
};
use cm_proto::chat::desktop::{self, ChatAppRequest};

use super::Runner;
use super::config::LaunchStart;

impl Runner {
    pub(super) async fn on_line(&mut self, number: u64, line: &[u8]) {
        let Some(mut message) = std::str::from_utf8(line)
            .ok()
            .and_then(|text| parse_line(text).ok())
        else {
            self.counters.unreadable_lines += 1;
            return;
        };
        if self.config.launch.plugin.is_some() && is_persons_words(&message) {
            self.take_from_plugin();
        }
        if self.config.launch.plugin.is_some()
            && let Some(tool) = forbidden_tool(&message)
        {
            // A plugin's conversation used a tool it never has: Claude Code's flags did not hold.
            // It ends here, before anything else of it is taken.
            tracing::error!(host = %self.host.id, tool, "a plugin's conversation used a tool beyond reading; it was ended");
            self.done();
            return;
        }
        self.of_copy(&mut message);
        if self.is_anothers(&message) {
            tracing::info!(host = %self.host.id, "Claude Code started another session beside the conversation; it stays with its own");
            return;
        }
        self.look_for_named_copy(&message).await;
        let message = self.as_shown(message).await;
        self.questions.route(&message);
        self.notice(&message);
        // A team's conversation keeps no card for a sub-session it asks for: it starts none, and
        // hears so at once (`chat::sub_sessions`).
        if self.config.owned.is_some()
            && matches!(&message, BridgeMessage::Permission(request) if request.kind == RequestKind::Session)
        {
            return;
        }
        self.feed(Input::Bridge {
            line: number,
            message,
        })
        .await;
    }

    /// Whether a `hello` is of another process than the one the conversation runs in. Going to
    /// its list of sessions (`←` on an empty prompt, `/bg`), Claude Code moves the session on
    /// to a new id and starts an empty one beside it, and each says `hello` with the plugin of
    /// the first. Neither has a record until something is said in it, which its turn tells: only
    /// then is the conversation that one. After a relaunch, or as a copy for another account
    /// (`account_copy.rs`), a `hello` names the conversation's own.
    fn is_anothers(&self, message: &BridgeMessage) -> bool {
        let BridgeMessage::Hello(hello) = message else {
            return false;
        };
        let may_name = !self.is_hello || self.conversation.is_relaunching() || self.may_name_copy();
        !may_name
            && hello.session.as_ref().is_some_and(|session| {
                self.session_now()
                    .is_some_and(|now| !now.eq_ignore_ascii_case(session))
            })
    }

    fn notice(&mut self, message: &BridgeMessage) {
        match message {
            BridgeMessage::Hello(hello) => {
                self.opener.runs_version(&self.host, &hello.cli);
                self.key_question_over();
                if let Some(session) = &hello.session {
                    self.reported(session);
                }
                if !self.is_hello {
                    self.is_hello = true;
                    // Of one before it, which a relaunch ended.
                    self.last_words = None;
                    if let Some(start) = &mut self.lead_start {
                        start.linked();
                    }
                    tracing::info!(
                        host = %self.host.id,
                        cli = %hello.cli,
                        plugin = ?hello.plugin,
                        tier = ?hello.tier,
                        is_managed = ?hello.managed,
                        "the chat's plugin is linked"
                    );
                    // Cards stay in the chat: only the daemon says where (protocol.md 已決定 2).
                    self.write_bridge(&BridgeCommand::View { view: View::Chat });
                    self.ask_repo();
                    self.rebuilt();
                }
                self.engine_settled();
                self.ask_title();
            }
            BridgeMessage::AppRequest { id, kind, input } => {
                let kind = match kind {
                    AppRequestKind::Sessions => desktop::AppRequestKind::Sessions,
                    AppRequestKind::SessionMessage => desktop::AppRequestKind::SessionMessage,
                    AppRequestKind::SessionModel => desktop::AppRequestKind::SessionModel,
                };
                self.app_request(id, kind, input.clone());
            }
            BridgeMessage::Permission(request) if request.kind == RequestKind::Session => {
                self.app_request(
                    &request.id,
                    desktop::AppRequestKind::StartSession,
                    request.input.clone(),
                );
            }
            BridgeMessage::Permission(request) => {
                tracing::info!(
                    host = %self.host.id,
                    id = %request.id,
                    kind = ?request.kind,
                    tool = %request.tool,
                    "Claude asks on a card"
                );
            }
            BridgeMessage::PermissionCancel { id, reason } => {
                tracing::info!(host = %self.host.id, %id, ?reason, "a card was withdrawn");
                if let Some(mut request) = self.app_requests.remove(id) {
                    request.is_withdrawn = true;
                    let _ = self.events.send(super::RunnerEvent::AppRequest(request));
                }
            }
            BridgeMessage::Answered { id, decision, .. } => {
                tracing::info!(host = %self.host.id, %id, ?decision, "the bridge took an answer");
                self.app_requests.remove(id);
            }
            BridgeMessage::AnswerRefused { id } => {
                tracing::info!(
                    host = %self.host.id,
                    %id,
                    "the bridge refused an answer: its request had expired"
                );
            }
            BridgeMessage::History(HistoryMessage::SessionTitle {
                request_id,
                title,
                is_custom,
                ..
            }) if request_id.starts_with(&format!("{}t-", self.request_prefix)) => {
                self.cli_title = title.clone();
                self.is_cli_title_custom = *is_custom;
                self.retitle();
            }
            BridgeMessage::Worktree(WorktreeMessage::WorktreeStatus {
                request_id,
                worktree,
                ..
            }) => {
                self.worktree.answered(request_id, worktree.as_ref());
                self.take_worktree_facts();
            }
            BridgeMessage::Worktree(WorktreeMessage::RepoInfo { request_id, repo }) => {
                self.worktree
                    .repo_answered(request_id, repo.default_branch.as_deref());
                self.take_worktree_facts();
            }
            BridgeMessage::Worktree(WorktreeMessage::WorktreeFailed { request_id }) => {
                self.worktree.repo_answered(request_id, None);
                self.take_worktree_facts();
            }
            BridgeMessage::Event { event } => self.notice_event(event),
            _ => {}
        }
    }

    fn notice_event(&mut self, event: &BridgeEvent) {
        match event {
            BridgeEvent::TurnStart { session, .. } => {
                if let Some(session) = session {
                    self.reported(session);
                }
                self.said();
            }
            BridgeEvent::UserRef { .. } => self.said(),
            BridgeEvent::TurnEnd { .. } => {
                if is_sign_in_failure(event) {
                    self.opener
                        .read_sign_ins(&self.host, "a chat's turn failed for its sign-in");
                }
                self.ask_title();
            }
            BridgeEvent::CommandOutput { name, .. } if name == "rename" || name == "resume" => {
                self.ask_title();
            }
            BridgeEvent::Cwd { cwd } => {
                self.worktree.reported(cwd, tokio::time::Instant::now());
                self.ask_worktree();
            }
            // What waits in the terminal and why: the plugin's own hook never ran (`skipped`),
            // or Claude Code said a dialog is up.
            BridgeEvent::Attention {
                reason, skipped, ..
            } => {
                tracing::info!(
                    host = %self.host.id,
                    ?reason,
                    is_skipped = skipped,
                    "Claude Code waits in its terminal"
                );
            }
            _ => {}
        }
    }

    /// The plugin named the session `claude` runs in; only an id ever reaches a command line.
    fn reported(&mut self, session: &str) {
        let session = session.to_ascii_lowercase();
        if cm_proto::chat::is_session_id(&session) {
            self.reported_session = Some(session);
        }
    }

    /// Something was said in the session: its file exists, to be resumed. A fork's past is the
    /// original's until it says otherwise, and neither the original nor the stand-in is ever a
    /// fork's own.
    fn said(&mut self) {
        if let Some(switch) = &mut self.account_switch {
            switch.settled();
        }
        let Some(session) = self.session_now() else {
            return;
        };
        if let Some(own) = own_session(&self.config.start, session) {
            self.own_session = Some(own);
        }
    }

    /// The session `claude` runs in as far as the runner knows: the plugin's word, else the
    /// conversation's id, which a fork's stand-in never is.
    fn session_now(&self) -> Option<String> {
        match (&self.reported_session, &self.stand_in) {
            (Some(session), _) => Some(session.clone()),
            (None, None) => Some(self.conversation.chat().session.clone()),
            (None, Some(_)) => None,
        }
    }

    /// Asks the bridge about the session's directory when that is due.
    pub(super) fn ask_worktree(&mut self) {
        let now = tokio::time::Instant::now();
        if let Some(path) = self.worktree.next(now) {
            let request_id = self.request_id('w');
            self.worktree.asked(request_id.clone(), now);
            self.write_bridge(&BridgeCommand::WorktreeStatus {
                request_id,
                path,
                detail: false,
            });
        }
        self.take_worktree_facts();
    }

    /// The repository's default branch, for the row that says the session started in a
    /// worktree.
    fn ask_repo(&mut self) {
        if !self.worktree.wants_repo() {
            return;
        }
        let request_id = self.request_id('r');
        self.worktree
            .asked_repo(request_id.clone(), tokio::time::Instant::now());
        self.write_bridge(&BridgeCommand::RepoInfo { request_id });
    }

    fn take_worktree_facts(&mut self) {
        if let Some(made) = self.worktree.take_made() {
            self.config.opens_again(made);
        }
        for fact in self.worktree.take_facts() {
            self.pending.push_back(Input::Fact(fact));
        }
    }

    fn app_request(
        &mut self,
        id: &str,
        kind: desktop::AppRequestKind,
        input: Option<serde_json::Value>,
    ) {
        let request = ChatAppRequest {
            id: id.to_owned(),
            kind,
            input,
            is_withdrawn: false,
        };
        self.app_requests.insert(id.to_owned(), request.clone());
        let _ = self.events.send(super::RunnerEvent::AppRequest(request));
    }

    pub(crate) fn write_bridge(&mut self, command: &BridgeCommand) {
        let Some(bridge) = &self.bridge else {
            return;
        };
        match command.encode() {
            Ok(line) => bridge.write(line),
            Err(_) => tracing::warn!(host = %self.host.id, "could not write a bridge command"),
        }
    }

    /// Claude Code's own title for the session, which the bridge reads from its file; a fork
    /// whose own id is not known yet has none to read.
    pub(super) fn ask_title(&mut self) {
        let Some(id) = self.session_now() else {
            return;
        };
        let request_id = self.request_id('t');
        self.write_bridge(&BridgeCommand::ReadTitle { request_id, id });
    }

    /// The title in the list's order (`docs/conversation-sync.md`): Claude Code's own, the
    /// first message's words, the folder's name. A name the person gave in the app is the
    /// list's own, above all of these.
    pub(super) fn retitle(&mut self) {
        let title = self
            .cli_title
            .clone()
            .or_else(|| {
                let words = self.first_words.as_deref()?;
                cm_conversations::prompt_title(words).title
            })
            .unwrap_or_else(|| folder_name(&self.host.cwd));
        if title != self.conversation.title() {
            self.pending.push_back(Input::Fact(Fact::Title(title)));
        }
    }
}

/// The session a conversation started as `start` writes once something was said in `session`:
/// never the one a fork came from.
fn own_session(start: &LaunchStart, session: String) -> Option<String> {
    match start {
        LaunchStart::Fork { session: origin } if *origin == session => None,
        _ => Some(session),
    }
}

/// The last part of a folder's path, on either system.
pub(crate) fn folder_name(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// A turn that ended in an error saying Claude Code is signed out, or that its sign-in ended.
fn is_sign_in_failure(event: &BridgeEvent) -> bool {
    matches!(event, BridgeEvent::TurnEnd { reason, detail, .. }
        if reason == "error" && crate::team::says_signed_out(detail))
}

/// The tool a bridge's line says Claude uses or asks to use, when a plugin's conversation never
/// has it (`crate::chat::plugin_tier::TOOLS`); the app's own sub-session tools ask the app
/// without a tool's line.
fn forbidden_tool(message: &BridgeMessage) -> Option<&str> {
    let tool = match message {
        BridgeMessage::Event {
            event: BridgeEvent::ToolStart { tool, .. },
        } => tool,
        BridgeMessage::Permission(request) => &request.tool,
        BridgeMessage::AppRequest { kind, .. } => {
            return Some(match kind {
                AppRequestKind::Sessions => "mcp__cm__list_sessions",
                AppRequestKind::SessionMessage => "mcp__cm__send_to_session",
                AppRequestKind::SessionModel => "mcp__cm__set_session_model",
            });
        }
        _ => return None,
    };
    (!crate::chat::plugin_tier::allows(tool)).then_some(tool.as_str())
}

/// Whether a bridge's line says words went in that are not a plugin's marked ones: the person's,
/// typed in the app, on a phone or in the terminal.
fn is_persons_words(message: &BridgeMessage) -> bool {
    matches!(message, BridgeMessage::Event {
        event: BridgeEvent::User { text, .. },
    } if !crate::plugins::said::is_whole_words(text.trim()))
}

impl Runner {
    /// The person sent something in a conversation a plugin opened: it is theirs for good, kept
    /// so with the conversation. Its limits stay until it ends.
    pub(super) fn take_from_plugin(&mut self) {
        let Some(launch) = &mut self.config.launch.plugin else {
            return;
        };
        if launch.is_taken_over {
            return;
        }
        launch.is_taken_over = true;
        tracing::info!(host = %self.host.id, "the person took over a plugin's conversation");
        self.after_input();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_never_owns_the_session_it_came_from() {
        const ORIGIN: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        const OWN: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let fork = LaunchStart::Fork {
            session: ORIGIN.into(),
        };
        assert_eq!(own_session(&fork, ORIGIN.into()), None);
        assert_eq!(own_session(&fork, OWN.into()).as_deref(), Some(OWN));
        let new = LaunchStart::New {
            session: ORIGIN.into(),
        };
        assert_eq!(own_session(&new, ORIGIN.into()).as_deref(), Some(ORIGIN));
    }

    #[test]
    fn names_a_folder_by_its_last_part_on_either_system() {
        assert_eq!(folder_name("/Users/someone/app/"), "app");
        assert_eq!(folder_name(r"C:\Users\someone\proj"), "proj");
        assert_eq!(folder_name("/"), "");
    }

    fn line(raw: serde_json::Value) -> BridgeMessage {
        cm_chat::wire::parse_line(&raw.to_string()).unwrap()
    }

    fn said(text: &str, origin: &str) -> BridgeMessage {
        line(serde_json::json!({
            "type": "event",
            "event": {"kind": "user", "text": text, "origin": origin, "images": 0},
        }))
    }

    #[test]
    fn whatever_the_person_sends_is_theirs_never_the_plugins_marked_words() {
        let plugin = cm_proto::PluginActor {
            id: "p-tidy".into(),
            slug: "tidy".into(),
            name: "Tidy".into(),
        };
        let marked = crate::plugins::said::words(&plugin, "List the TODOs");
        assert!(!is_persons_words(&said(&marked, "composer")));
        for (text, origin) in [
            ("typed in the terminal", "terminal"),
            ("sent from the app", "composer"),
            ("[Message from plugin “Tidy”] posing", "queue"),
        ] {
            assert!(is_persons_words(&said(text, origin)), "{text}");
        }
        let tool = line(serde_json::json!({
            "type": "event",
            "event": {"kind": "tool_start", "id": "t1", "tool": "Read"},
        }));
        assert!(!is_persons_words(&tool));
    }

    #[test]
    fn a_tool_beyond_reading_is_forbidden_however_it_shows() {
        let started = |tool: &str| {
            line(serde_json::json!({
                "type": "event",
                "event": {"kind": "tool_start", "id": "t1", "tool": tool},
            }))
        };
        for tool in ["Read", "Grep", "Glob"] {
            assert_eq!(forbidden_tool(&started(tool)), None, "{tool}");
        }
        for tool in [
            "Bash",
            "Write",
            "Edit",
            "WebFetch",
            "Agent",
            "mcp__cm__start_session",
        ] {
            assert_eq!(forbidden_tool(&started(tool)), Some(tool), "{tool}");
        }
    }

    fn turn_end(reason: &str, detail: &str) -> BridgeEvent {
        BridgeEvent::TurnEnd {
            turn: "t1".into(),
            reason: reason.into(),
            detail: detail.into(),
            duration_ms: None,
            usage: None,
            cost_usd: None,
            is_cut: false,
        }
    }

    #[test]
    fn only_a_failed_turn_that_names_the_sign_in_counts() {
        let expired = "Failed to authenticate: OAuth session expired and could not be refreshed";
        assert!(is_sign_in_failure(&turn_end("error", expired)));
        assert!(is_sign_in_failure(&turn_end(
            "error",
            "Invalid API key · Please run /login"
        )));
        assert!(!is_sign_in_failure(&turn_end("end_turn", expired)));
        assert!(!is_sign_in_failure(&turn_end(
            "error",
            "API Error: 529 Overloaded"
        )));
    }
}
