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
        let Some(message) = std::str::from_utf8(line)
            .ok()
            .and_then(|text| parse_line(text).ok())
        else {
            self.counters.unreadable_lines += 1;
            return;
        };
        self.questions.route(&message);
        self.notice(&message);
        // A team's conversation keeps no card for a sub-session it asks for: nobody answers
        // one there (`chat::sub_sessions` leaves teams alone), as before the rules moved.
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

    fn notice(&mut self, message: &BridgeMessage) {
        match message {
            BridgeMessage::Hello(hello) => {
                if let Some(session) = &hello.session {
                    self.reported(session);
                }
                if !self.is_hello {
                    self.is_hello = true;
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
            BridgeMessage::ImageFailed { id, .. } => self.images.failed(id),
            BridgeMessage::History(HistoryMessage::SessionTitle {
                request_id, title, ..
            }) if request_id.starts_with(&format!("{}t-", self.request_prefix)) => {
                self.cli_title = title.clone();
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
                    self.opener.sign_in_failed(&self.host);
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
    fn ask_title(&mut self) {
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

    fn turn_end(reason: &str, detail: &str) -> BridgeEvent {
        BridgeEvent::TurnEnd {
            turn: "t1".into(),
            reason: reason.into(),
            detail: detail.into(),
            duration_ms: None,
            usage: None,
            cost_usd: None,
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
