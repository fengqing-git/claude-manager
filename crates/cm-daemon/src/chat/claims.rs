//! One `claude` for one conversation (stage2.md, 一段對話一個程序): the app's own engine never
//! takes up a conversation the daemon's runner runs, and `chat.start` never one the app's own
//! `claude` runs. Both are checked under the lock `chat.start` holds until its runner is in the
//! table, so two starts at once cannot both pass; a tab that wants such a conversation watches
//! the runner's instead.

use cm_proto::chat::ChatRef;
use cm_proto::{ApiError, ErrorCode, Program};

use super::service::{ChatService, Found};

/// Held while the app's own engine starts `claude` on a conversation: no `chat.start` takes it
/// up meanwhile.
pub(crate) struct AppClaim<'a> {
    _starts: tokio::sync::MutexGuard<'a, super::start::Starts>,
}

/// The daemon's runner runs the conversation: a viewer joins it, nothing starts it again.
pub(crate) fn runs_on_daemon() -> ApiError {
    ApiError::new(
        ErrorCode::ConversationInUse,
        "the background service runs this conversation",
    )
    .with_param("place", "daemon")
}

/// A tab on the app's own engine runs the conversation's `claude`.
pub(crate) fn runs_on_app() -> ApiError {
    ApiError::new(
        ErrorCode::ConversationInUse,
        "a tab on the app's engine runs this conversation",
    )
    .with_param("place", "app")
}

/// The session a `claude` command line writes on in: `--resume <id>` unless it forks, and
/// `--session-id <id>`. Anything else (a fork, `--continue`, no id) takes none up by name.
pub(crate) fn taken_up(program: &Program) -> Option<String> {
    let Program::Claude { args } = program else {
        return None;
    };
    let mut resumed = None;
    let mut named = None;
    let mut is_fork = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let (flag, inline) = match word.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (word.as_str(), None),
        };
        let mut value = || inline.map(str::to_owned).or_else(|| words.next().cloned());
        match flag {
            "--resume" | "-r" => resumed = value(),
            "--session-id" => named = value(),
            "--fork-session" => is_fork = true,
            _ => {}
        }
    }
    let session = if is_fork { named } else { named.or(resumed) }?;
    let session = session.to_ascii_lowercase();
    cm_proto::chat::is_session_id(&session).then_some(session)
}

impl ChatService {
    /// The app's own engine is about to start `claude` on `instance`'s `session`: refused while
    /// the daemon's runner runs it. Holding the claim keeps `chat.start` from taking it up until
    /// the app's host says it runs it.
    pub(crate) async fn claim_for_app(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<AppClaim<'_>, ApiError> {
        let starts = self.starts.lock().await;
        let chat = ChatRef {
            instance: cm_proto::chat::InstanceId::from(instance.as_uuid()),
            session: session.to_owned(),
        };
        if self.runs_claude(&chat) {
            tracing::info!(%instance, "the app's engine was kept from a conversation the daemon runs");
            return Err(runs_on_daemon());
        }
        Ok(AppClaim { _starts: starts })
    }

    /// Whether a runner runs `chat`'s `claude` now, or will again once it is rebuilt, under
    /// whichever account sees the conversation.
    pub(crate) fn runs_claude(&self, chat: &ChatRef) -> bool {
        match self.find(&self.resolve(chat)) {
            Found::Live(live) => {
                live.runner.status().borrow().ended.is_none() && live.host.lock().is_live()
            }
            Found::Ended { .. } | Found::Closed => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const OWN: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn claude(args: &[&str]) -> Program {
        Program::Claude {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    #[test]
    fn finds_the_session_a_command_line_writes_on_in() {
        let settings = r#"{"env":{"CM_RENDEZVOUS":"/x"}}"#;
        for args in [
            vec!["--settings", settings, "--resume", SESSION],
            vec!["--resume", &SESSION.to_ascii_uppercase()],
            vec!["-r", SESSION, "--permission-mode", "auto"],
            vec!["--session-id", SESSION],
        ] {
            assert_eq!(
                taken_up(&claude(&args)).as_deref(),
                Some(SESSION),
                "{args:?}"
            );
        }
        let inline = format!("--resume={SESSION}");
        assert_eq!(taken_up(&claude(&[&inline])).as_deref(), Some(SESSION));
    }

    #[test]
    fn a_fork_or_a_command_line_without_an_id_takes_nothing_up() {
        assert_eq!(
            taken_up(&claude(&["--resume", SESSION, "--fork-session"])),
            None
        );
        assert_eq!(
            taken_up(&claude(&[
                "--resume",
                SESSION,
                "--fork-session",
                "--session-id",
                OWN
            ]))
            .as_deref(),
            Some(OWN),
            "a fork named in advance writes in its own"
        );
        for args in [
            vec!["--continue"],
            vec!["--resume"],
            vec!["--resume", "not-a-session"],
            vec!["--plugin-dir", "/p"],
        ] {
            assert_eq!(taken_up(&claude(&args)), None, "{args:?}");
        }
        assert_eq!(
            taken_up(&Program::Shell {
                argv: Some(vec!["claude".into(), "--resume".into(), SESSION.into()]),
            }),
            None,
            "what a shell runs is the person's own"
        );
    }
}
