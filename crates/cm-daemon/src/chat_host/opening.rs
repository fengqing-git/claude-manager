//! Starting a held session from `terminal.attach` with `host`: the role is reserved and the
//! account started as for any session, but in a task of the host's, so that the client
//! leaving meanwhile leaves the start going. The client watches from the beginning.

use std::sync::Arc;

use cm_proto::{
    ApiError, BootPhase, ChatHostRole, ErrorCode, InstanceState, NoticeCode, SessionKind,
    SetupState, TtySize,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::host::Host;
use super::keeper::{self, Kept};
use super::lifecycle::{NewLog, Outcome, Reservation, Reserved};
use super::line_log::LineLog;
use super::roles::BridgeFile;
use super::screen::TerminalSize;
use super::terminal_log::TerminalLog;
use super::watch::Watching;
use crate::instance::{InstanceHandle, OpenedSession, SessionOpen};
use crate::runtime::SessionInput;
use crate::team::SubSessionGuard;

/// A checked `terminal.attach` for a host's role.
pub(crate) struct HeldStart {
    pub(crate) handle: InstanceHandle,
    pub(crate) open: SessionOpen,
    pub(crate) clipboard: bool,
    pub(crate) sub_session: Option<SubSessionGuard>,
}

/// A role the daemon opened for itself: its input, in order with any viewer's, and its end.
pub(crate) struct Owned {
    pub(crate) generation: u64,
    pub(crate) input: mpsc::Sender<SessionInput>,
    pub(crate) stop: CancellationToken,
}

/// Reserves `role` and starts its session; the viewer returned watches it from its start.
/// A host the daemon runs opens its roles itself.
pub(crate) fn start(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
    viewer_id: u64,
) -> Result<Watching, ApiError> {
    if host.lock().is_daemons() {
        return Err(ApiError::invalid_request(
            "the daemon runs this chat's programs itself",
        ));
    }
    let (reserved, opening) = prepare(host, role, start, Some(viewer_id))?;
    let watching = reserved
        .watching
        .ok_or_else(|| ApiError::internal("the session has no viewer"))?;
    tokio::spawn(open(opening));
    Ok(watching)
}

/// Reserves `role` of a host the daemon runs and starts its session, with nobody watching.
pub(crate) fn start_owned(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
) -> Result<Owned, ApiError> {
    if !host.lock().is_daemons() {
        return Err(ApiError::invalid_request("the app runs this chat"));
    }
    let (reserved, opening) = prepare(host, role, start, None)?;
    tokio::spawn(open(opening));
    Ok(Owned {
        generation: reserved.generation,
        input: reserved.input,
        stop: reserved.stop,
    })
}

struct ReservedRole {
    generation: u64,
    input: mpsc::Sender<SessionInput>,
    stop: CancellationToken,
    watching: Option<Watching>,
}

fn prepare(
    host: Arc<Host>,
    role: ChatHostRole,
    start: HeldStart,
    viewer_id: Option<u64>,
) -> Result<(ReservedRole, Opening), ApiError> {
    let is_claude = start.open.kind == SessionKind::Claude;
    let log = match (role, &start.open.request.tty) {
        (ChatHostRole::Terminal, Some(tty)) => {
            let size = TtySize {
                cols: tty.cols,
                rows: tty.rows,
            };
            let size = TerminalSize::try_from(size)
                .map_err(|_| ApiError::invalid_request("invalid terminal size"))?;
            NewLog::Terminal(Box::new(TerminalLog::new(size)))
        }
        (ChatHostRole::Bridge, None) => NewLog::Bridge,
        _ => {
            return Err(ApiError::invalid_request(
                "a chat's terminal runs in a terminal, its bridge on pipes",
            ));
        }
    };
    let Reserved {
        generation,
        inputs,
        input,
        stop,
        bridge,
        watching,
    } = host.reserve(Reservation {
        role,
        log,
        clipboard: start.clipboard,
        accepts_images: role == ChatHostRole::Terminal && is_claude,
        viewer_id,
    })?;
    let reserved = ReservedRole {
        generation,
        input,
        stop: stop.clone(),
        watching,
    };
    let opening = Opening {
        host,
        role,
        generation,
        start,
        inputs,
        stop,
        bridge,
        is_claude,
    };
    Ok((reserved, opening))
}

struct Opening {
    host: Arc<Host>,
    role: ChatHostRole,
    generation: u64,
    start: HeldStart,
    inputs: mpsc::Receiver<SessionInput>,
    stop: CancellationToken,
    bridge: Option<BridgeFile>,
    is_claude: bool,
}

/// Why a session did not get to run.
enum Failure {
    Failed(ApiError),
    /// The account stopped before it could.
    AccountStopped,
    /// `close`, `chatHost.end`, or another session for the role.
    Stopped,
}

async fn open(opening: Opening) {
    let Opening {
        host,
        role,
        generation,
        start,
        inputs,
        stop,
        bridge,
        is_claude,
    } = opening;
    let HeldStart {
        handle,
        open,
        sub_session,
        ..
    } = start;
    let report = |phase| host.progress(role, generation, phase);
    let opening = async {
        if let Some(file) = &bridge {
            let folder = host.run_folder.join(format!("bridge-{generation}"));
            let log = tokio::task::spawn_blocking(move || LineLog::create(folder))
                .await
                .map_err(|_| {
                    Failure::Failed(ApiError::internal("could not keep the bridge's lines"))
                })?
                .map_err(|error| {
                    Failure::Failed(crate::errors::internal(
                        "could not keep the bridge's lines",
                        &error,
                    ))
                })?;
            *file.lock() = Some(log);
        }
        boot(&handle, &report).await?;
        let mut opened = handle.open_session(open).await.map_err(Failure::Failed)?;
        if let Some(ready) = opened.io.ready.take() {
            wait_ready(ready, &handle, is_claude, &report).await?;
        }
        Ok::<OpenedSession, Failure>(opened)
    };
    let opened = tokio::select! {
        opened = opening => opened,
        () = stop.cancelled() => Err(Failure::Stopped),
    };
    let (error, account) = match opened {
        Ok(opened) => {
            if stop.is_cancelled() || !host.running(role, generation) {
                // Dropping the session ends it; whatever replaced it has the role now.
                drop(opened);
                host.session_ended(role, generation, Outcome::Failed(stopped()), None);
                return;
            }
            tracing::info!(host = %host.id, session = %opened.info.id, ?role, "held session opened");
            keeper::keep(Kept {
                host,
                role,
                generation,
                opened,
                inputs,
                stop,
                bridge,
                sub_session,
            })
            .await;
            return;
        }
        Err(Failure::Failed(error)) => (error, None),
        Err(Failure::AccountStopped) => (
            ApiError::new(
                ErrorCode::Cancelled,
                "the account stopped before the session could open",
            ),
            Some(NoticeCode::InstanceStopping),
        ),
        Err(Failure::Stopped) => (stopped(), None),
    };
    host.session_ended(role, generation, Outcome::Failed(error), account);
}

fn stopped() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "the session was stopped before it opened",
    )
}

/// Starts the account if needed and waits for it to run, reporting each phase.
async fn boot(handle: &InstanceHandle, report: &impl Fn(BootPhase)) -> Result<(), Failure> {
    let mut status = handle.watch_status();
    if status.borrow().state != InstanceState::Running {
        handle.start(false).await.map_err(Failure::Failed)?;
    }
    let mut reported = None;
    loop {
        let state = status.borrow_and_update().state.clone();
        match state {
            InstanceState::Running => return Ok(()),
            InstanceState::Starting { phase } => {
                if reported != Some(phase) {
                    reported = Some(phase);
                    report(phase);
                }
            }
            InstanceState::Failed { error } => return Err(Failure::Failed(error)),
            InstanceState::Stopped | InstanceState::Stopping | InstanceState::Deleting => {
                return Err(Failure::AccountStopped);
            }
        }
        if status.changed().await.is_err() {
            return Err(Failure::Failed(gone()));
        }
    }
}

/// Waits for a session that opens in the background, reporting Claude Code's first-time setup.
async fn wait_ready(
    mut ready: oneshot::Receiver<Result<(), ApiError>>,
    handle: &InstanceHandle,
    is_claude: bool,
    report: &impl Fn(BootPhase),
) -> Result<(), Failure> {
    let mut status = handle.watch_status();
    let mut is_reported = false;
    loop {
        let is_setting_up = matches!(
            status.borrow_and_update().setup,
            Some(SetupState::Pending | SetupState::Running { .. } | SetupState::Failed { .. })
        );
        if is_claude && is_setting_up && !is_reported {
            is_reported = true;
            report(BootPhase::FirstTimeSetup);
        }
        tokio::select! {
            opened = &mut ready => return match opened {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Failure::Failed(error)),
                Err(_) => Err(Failure::Failed(ApiError::internal("the session went away before it opened"))),
            },
            changed = status.changed() => if changed.is_err() {
                return Err(Failure::Failed(gone()));
            },
        }
    }
}

fn gone() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "the account no longer exists")
}
