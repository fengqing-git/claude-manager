//! One `claude` for one conversation (stage2.md, 一段對話一個程序): the app's own engine never
//! takes up a conversation the daemon's runner runs, and `chat.start` never one the app's own
//! `claude` runs. Both are checked under the lock `chat.start` holds until its runner is in the
//! table, so two starts at once cannot both pass; a tab that wants such a conversation watches
//! the runner's instead. While a conversation goes over to the account's Claude Desktop, neither
//! takes it up; one that a Claude Desktop has open, `chat.start` takes up only when it says that
//! the person chose to (`takeOver`). An account's Linux may take seconds to say what is open
//! there, so it is asked before the lock, and under it only when that may have changed
//! (`ahead` and `still` in `owners.rs`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::{ApiError, ErrorCode, Program};

use super::owners::InDesktop;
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

/// The account's Claude Desktop is being handed the conversation (`conversations::in_desktop`).
pub(crate) fn goes_to_desktop() -> ApiError {
    ApiError::new(
        ErrorCode::ConversationInUse,
        "Claude Desktop is taking this conversation up",
    )
    .with_param("place", "desktop")
}

/// An account's Claude Desktop has the conversation open, or may have it open.
pub(super) fn open_in_desktop(found: InDesktop) -> ApiError {
    let why = if found.is_unsure {
        "it could not be told in time whether Claude Desktop has this conversation open"
    } else {
        "Claude Desktop has this conversation open"
    };
    let error = ApiError::new(ErrorCode::ConversationInUse, why)
        .with_param("place", "openInDesktop")
        .with_param("instance", found.account);
    if found.is_unsure {
        error.with_param("unsure", true)
    } else {
        error
    }
}

/// The sessions on their way to Claude Desktop, with the accounts whose Claude Desktop takes
/// each up, one for every time it is handed over.
#[derive(Default)]
pub(crate) struct ToDesktop {
    sessions: Mutex<HashMap<String, Vec<InstanceId>>>,
    /// Counts every hand-over as it begins and as it is over.
    handovers: AtomicU64,
}

impl ToDesktop {
    /// Goes up as a conversation is handed over, under the lock of `starts`, and again as that is
    /// over: from then on Claude Desktop may have it open.
    pub(super) fn handovers(&self) -> u64 {
        self.handovers.load(Ordering::Relaxed)
    }

    fn takers(&self, session: &str) -> Vec<InstanceId> {
        self.lock().get(session).cloned().unwrap_or_default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<InstanceId>>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Held while an account's Claude Desktop takes a conversation up: nothing starts `claude` on it
/// here until Claude Desktop did not take it, or its own Claude Code says that it has it.
pub(crate) struct DesktopClaim {
    sessions: Arc<ToDesktop>,
    instance: InstanceId,
    session: String,
}

impl Drop for DesktopClaim {
    fn drop(&mut self) {
        let mut sessions = self.sessions.lock();
        // Under this lock, so that whoever finds the taker gone sees it too.
        self.sessions.handovers.fetch_add(1, Ordering::Relaxed);
        if let Some(takers) = sessions.get_mut(&self.session) {
            if let Some(this) = takers.iter().position(|taker| *taker == self.instance) {
                takers.swap_remove(this);
            }
            if takers.is_empty() {
                sessions.remove(&self.session);
            }
        }
    }
}

/// The sessions a `claude` command line names, as written there.
#[derive(Default)]
struct Named {
    resumed: Option<String>,
    own: Option<String>,
    is_fork: bool,
}

fn named(program: &Program) -> Named {
    let mut named = Named::default();
    let Program::Claude { args } = program else {
        return named;
    };
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let (flag, inline) = match word.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (word.as_str(), None),
        };
        let mut value = || inline.map(str::to_owned).or_else(|| words.next().cloned());
        match flag {
            "--resume" | "-r" => named.resumed = value(),
            "--session-id" => named.own = value(),
            "--fork-session" => named.is_fork = true,
            _ => {}
        }
    }
    named
}

fn session_id(word: &str) -> Option<String> {
    let session = word.to_ascii_lowercase();
    cm_proto::chat::is_session_id(&session).then_some(session)
}

/// The session a `claude` command line writes on in: `--resume <id>` unless it forks, and
/// `--session-id <id>`. Anything else (a fork, `--continue`, no id) takes none up by name.
pub(crate) fn taken_up(program: &Program) -> Option<String> {
    let Named {
        resumed,
        own,
        is_fork,
    } = named(program);
    let session = if is_fork { own } else { own.or(resumed) }?;
    session_id(&session)
}

/// The conversation whose record a `claude` command line goes on from, forked or not, when it
/// names one.
pub(crate) fn gone_on_from(program: &Program) -> Option<String> {
    session_id(&named(program).resumed?)
}

/// Whether a `claude` command line goes on from the record of an earlier conversation: the one it
/// names, forked or not, or the last.
pub(crate) fn reads_a_record(program: &Program) -> bool {
    let Program::Claude { args } = program else {
        return false;
    };
    args.iter().any(|word| {
        matches!(word.as_str(), "--resume" | "-r" | "--continue" | "-c")
            || word.starts_with("--resume=")
    })
}

impl ChatService {
    /// The app's own engine is about to start `claude` on `instance`'s `session`: refused while
    /// the daemon's runner runs it. Holding the claim keeps `chat.start` from taking it up until
    /// the app's host says it runs it.
    pub(crate) async fn claim_for_app(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Result<AppClaim<'_>, ApiError> {
        let starts = self.starts.lock().await;
        let chat = ChatRef {
            instance: cm_proto::chat::InstanceId::from(instance.as_uuid()),
            session: session.to_owned(),
        };
        self.refuse_what_goes_to_desktop(session)?;
        if self.runs_claude(&chat) {
            tracing::info!(%instance, "the app's engine was kept from a conversation the daemon runs");
            return Err(runs_on_daemon());
        }
        Ok(AppClaim { _starts: starts })
    }

    /// `instance`'s Claude Desktop is about to be handed `session`. A start under way has its
    /// runner in the table, or was refused, once this returns.
    pub(crate) async fn claim_for_desktop(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> DesktopClaim {
        let _starts = self.starts.lock().await;
        self.to_desktop.handovers.fetch_add(1, Ordering::Relaxed);
        self.to_desktop
            .lock()
            .entry(session.to_owned())
            .or_default()
            .push(instance);
        DesktopClaim {
            sessions: Arc::clone(&self.to_desktop),
            instance,
            session: session.to_owned(),
        }
    }

    /// The accounts whose Claude Desktop takes `session` up now, which their Linux may not say
    /// yet.
    pub(crate) fn desktops_taking_up(&self, session: &str) -> Vec<InstanceId> {
        self.to_desktop.takers(session)
    }

    /// Under the lock of `starts`, for what would write on in `session`.
    pub(super) fn refuse_what_goes_to_desktop(&self, session: &str) -> Result<(), ApiError> {
        if self.to_desktop.takers(session).is_empty() {
            Ok(())
        } else {
            Err(goes_to_desktop())
        }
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

    #[test]
    fn a_fork_goes_on_from_the_record_it_names_too() {
        let inline = format!("--resume={SESSION}");
        for args in [
            vec!["--resume", SESSION],
            vec!["-r", SESSION, "--fork-session"],
            vec!["--resume", SESSION, "--fork-session", "--session-id", OWN],
            vec![inline.as_str()],
        ] {
            assert_eq!(
                gone_on_from(&claude(&args)).as_deref(),
                Some(SESSION),
                "{args:?}"
            );
        }
        for args in [
            vec!["--continue"],
            vec!["--resume"],
            vec!["--resume", "not-a-session"],
            vec!["--session-id", OWN],
        ] {
            assert_eq!(gone_on_from(&claude(&args)), None, "{args:?}");
        }
    }
}
