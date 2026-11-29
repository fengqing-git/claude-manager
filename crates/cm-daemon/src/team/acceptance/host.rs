//! What a background review needs from the daemon: whether the main account runs, where a
//! conversation is open, and its conversation resumed as one of the account's own sessions.

use std::path::PathBuf;
use std::sync::Weak;
use std::time::Duration;

use cm_model::{InstanceId, SessionId};
use cm_proto::{ClientKind, InstanceState, Program, SessionKind, SetupState, TerminalEnv};
use futures::future::BoxFuture;

use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::instance::SessionOpen;
use crate::runtime::SessionRequest;
use crate::team::linux::{self, Process};

/// How long one place may take to say whether it has a conversation open.
const ASK_LIMIT: Duration = Duration::from_secs(5);

/// Where a conversation is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    ThisComputer,
    Account(InstanceId),
    /// The account's Claude Desktop (桌面版): the Claude Code of its Code tab holds it.
    Desktop(InstanceId),
}

pub(crate) trait Host: Send + Sync + 'static {
    /// Whether programs can run in the account now. Never starts it.
    fn is_ready(&self, account: InstanceId) -> bool;

    /// Whether the account's Claude Desktop is open or opening (`desktop.open`).
    fn is_desktop_open(&self, account: InstanceId) -> bool;

    /// Where the conversation is open now, if anywhere: this computer's own Claude Code or
    /// any account's Linux. An error when a place could not say.
    fn open_in(&self, conversation: String) -> BoxFuture<'static, Result<Option<Place>, String>>;

    /// Starts `claude` with `args` in the account's Linux at `cwd` (a path on this computer
    /// inside a folder shared with it), as one of the account's own sessions: with its MCP
    /// servers and the team tools, and without a terminal.
    fn resume(
        &self,
        account: InstanceId,
        args: Vec<String>,
        cwd: PathBuf,
        origin: String,
    ) -> BoxFuture<'static, Result<Process, String>>;
}

/// The daemon's accounts.
pub(crate) struct DaemonHost {
    daemon: Weak<Daemon>,
}

impl DaemonHost {
    pub(crate) fn new(daemon: Weak<Daemon>) -> Self {
        Self { daemon }
    }
}

impl Host for DaemonHost {
    fn is_ready(&self, account: InstanceId) -> bool {
        let Some(daemon) = self.daemon.upgrade() else {
            return false;
        };
        let status = daemon.instances.status(account);
        status.state == InstanceState::Running
            && !matches!(
                status.setup,
                Some(SetupState::Pending | SetupState::Running { .. })
            )
    }

    fn is_desktop_open(&self, account: InstanceId) -> bool {
        self.daemon
            .upgrade()
            .is_some_and(|daemon| daemon.desktop.is_open(account))
    }

    fn open_in(&self, conversation: String) -> BoxFuture<'static, Result<Option<Place>, String>> {
        let daemon = self.daemon.upgrade();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            open_in(&daemon, &conversation).await
        })
    }

    fn resume(
        &self,
        account: InstanceId,
        args: Vec<String>,
        cwd: PathBuf,
        origin: String,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let daemon = self.daemon.upgrade();
        Box::pin(async move {
            let daemon = daemon.ok_or("Claude Manager is stopping")?;
            let handle = daemon
                .instances
                .get(account)
                .ok_or("the account no longer exists")?;
            let cwd = cwd
                .to_str()
                .ok_or("the folder's path is not valid text")?
                .to_owned();
            let open = SessionOpen {
                id: SessionId::generate(),
                request: SessionRequest {
                    program: Program::Claude { args },
                    cwd,
                    tty: None,
                    env: TerminalEnv::default(),
                    is_command_line: false,
                    // The main account's own conversation: it reviews with the team tools.
                    is_team_task: false,
                    task_tools: None,
                    lead_tools: None,
                    task_env: Vec::new(),
                },
                kind: SessionKind::Claude,
                client: ClientKind::Cli,
                origin,
            };
            linux::start(&handle, open).await
        })
    }
}

/// Like deleting a conversation asks (`conversations::delete`), strictly: a place that cannot
/// say counts as an error, so nothing writes beside a process that may hold it.
async fn open_in(daemon: &Daemon, conversation: &str) -> Result<Option<Place>, String> {
    let session = conversation.to_ascii_lowercase();
    let here = {
        let session = session.clone();
        tokio::task::spawn_blocking(move || crate::conversations::open_here(&session)).await
    };
    match here {
        Ok(Ok(open)) if !open.is_empty() => return Ok(Some(Place::ThisComputer)),
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::warn!(error = %Chain(&error), "could not tell whether this computer's Claude Code has a conversation open");
            return Err("this computer's Claude Code could not say".into());
        }
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not tell whether this computer's Claude Code has a conversation open");
            return Err("this computer's Claude Code could not say".into());
        }
    }
    let asks = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .filter_map(|(id, handle)| Some((id, handle.account()?.clone())))
        .map(|(id, account)| {
            let session = session.clone();
            async move {
                let answer =
                    tokio::time::timeout(ASK_LIMIT, account.checked_open_conversations()).await;
                // Whether it holds it, and whether it is Claude Desktop's Code tab that does.
                let answer = match answer {
                    Ok(Ok(open)) => Ok(open
                        .iter()
                        .filter(|open| open.session.eq_ignore_ascii_case(&session))
                        .map(|open| open.desktop)
                        .reduce(|left, right| left || right)),
                    Ok(Err(error)) => Err(error.code.to_string()),
                    Err(_) => Err("timeout".to_owned()),
                };
                (id, answer)
            }
        });
    let mut is_unsure = false;
    for (id, answer) in futures::future::join_all(asks).await {
        match answer {
            Ok(Some(true)) => return Ok(Some(Place::Desktop(id))),
            Ok(Some(false)) => return Ok(Some(Place::Account(id))),
            Ok(None) => {}
            Err(why) => {
                tracing::warn!(instance = %id, why, "an account could not say whether a conversation is open");
                is_unsure = true;
            }
        }
    }
    if is_unsure {
        Err("an account could not say".into())
    } else {
        Ok(None)
    }
}
