//! Getting past a background service that holds the data folder but does not answer: no
//! request reaches it, so it can only be stopped from outside, and only when
//! `cm_platform::DaemonProcess` verifies it as this app's own `cm-daemon`, run by this user.

use std::io;
use std::path::Path;
use std::time::Duration;

use cm_model::Profile;
use cm_platform::ipc::{self, Stream as IpcStream};
use cm_platform::{DaemonProcess, Paths, Stopped, profile_from_env, recorded_daemon_pid};
use cm_proto::{ApiError, ClientKind, ErrorCode, FrameCodec, Welcome};
use tokio_util::codec::Framed;

use crate::establish::{self, Connection};
use crate::options::{ConnectOptions, Replace};

/// SIGTERM makes the daemon stop its accounts and exit: they are forced after 15 seconds (25
/// while Claude Desktop is open), which takes up to 5 seconds more. Killing it sooner would
/// kill their Linux in the middle of shutting down.
const STOP_GRACE: Duration = Duration::from_secs(40);
/// A daemon whose socket takes longer than this to accept is looked up by its pid file.
const CONNECT_WAIT: Duration = Duration::from_secs(2);

/// Replaces a daemon that accepted the connection but did not answer the handshake, when it
/// runs another copy of the app than the one this client starts (a translocated or older
/// copy): it would never answer this client. One that runs this very program is left alone
/// (the person can restart it), as is one that can't be verified.
pub(crate) async fn replace_silent(
    connection: &Connection,
    options: &ConnectOptions,
) -> Result<(), ApiError> {
    let Some(program) = options.startable_program().map(Path::to_owned) else {
        return Err(establish::silent());
    };
    let pid = ipc::peer_process_id(connection.get_ref()).map_err(|error| {
        tracing::warn!(%error, "could not tell which process holds the background service's socket");
        establish::silent()
    })?;
    let profile = profile_from_env().map_err(|error| ApiError::internal(error.to_string()))?;
    let process = inspect(pid, profile).await.map_err(|error| {
        tracing::warn!(pid, code = %error.code, "could not look at the process holding the background service's socket");
        establish::silent()
    })?;
    let Some(process) = process else {
        return Ok(());
    };
    if let Some(refusal) = process.refusal() {
        tracing::warn!(pid, %refusal, "a process that does not answer holds the background service's socket; leaving it alone");
        return Err(establish::silent());
    }
    let (process, is_other_copy) = blocking(move || {
        let is_other_copy = process.runs_program(&program) == Some(false);
        Ok((process, is_other_copy))
    })
    .await?;
    if !is_other_copy {
        tracing::warn!(pid, "the background service does not answer");
        return Err(establish::silent());
    }
    tracing::info!(
        pid,
        "replacing a background service that does not answer and runs another copy of the app"
    );
    stop(process).await
}

/// The process serving `paths`' data folder: the one listening on its socket, or else the one
/// its pid file names while it holds the lock. `None` when nothing holds it. Connecting to a
/// daemon that answers costs it one connection that closes without a word.
pub async fn find_daemon(paths: &Paths) -> Result<Option<DaemonProcess>, ApiError> {
    Ok(locate(paths).await?.map(|(process, _)| process))
}

/// Stops whatever holds `paths`' data folder and starts `options.daemon_program` in its place,
/// returning once the new daemon answers. A daemon that still answers is asked to stop, as an
/// outdated one is; one that does not is stopped from outside, and only when it is verified as
/// this app's. Running accounts stop either way. For the person's explicit request: the app's
/// automatic replacement never stops a daemon that runs this very program.
pub async fn restart_daemon(options: &ConnectOptions, paths: &Paths) -> Result<Welcome, ApiError> {
    if options.startable_program().is_none() {
        return Err(ApiError::invalid_request(
            if cm_platform::is_remote_daemon() {
                "the background service runs on another computer, which restarts it"
            } else {
                "this program does not start the background service"
            },
        ));
    }
    if let Some((process, stream)) = locate(paths).await? {
        let has_stopped = match stream {
            Some(stream) => ask_to_stop(stream, options.client, paths).await,
            None => false,
        };
        if !has_stopped {
            if let Some(refusal) = process.refusal() {
                tracing::warn!(pid = process.pid(), %refusal, "will not stop the process holding the background service's folder");
                return Err(ApiError::new(
                    ErrorCode::Busy,
                    format!(
                        "the process holding the background service's folder is not this app's background service: {refusal}"
                    ),
                ));
            }
            tracing::info!(
                pid = process.pid(),
                "stopping a background service that does not answer"
            );
            stop(process).await?;
        }
    }
    let options = ConnectOptions {
        replace: Replace::Never,
        ..options.clone()
    };
    let (_connection, welcome) = establish::open(&options).await?;
    Ok(welcome)
}

async fn locate(paths: &Paths) -> Result<Option<(DaemonProcess, Option<IpcStream>)>, ApiError> {
    let socket = paths.socket();
    let (pid, stream) = match tokio::time::timeout(CONNECT_WAIT, ipc::connect(&socket)).await {
        Ok(Ok(stream)) => match ipc::peer_process_id(&stream) {
            Ok(pid) => (Some(pid), Some(stream)),
            Err(error) => {
                tracing::warn!(%error, "could not tell which process holds the background service's socket");
                (None, None)
            }
        },
        Ok(Err(error)) if !establish::is_absent(&error) => {
            tracing::debug!(%error, "could not connect to the background service");
            (None, None)
        }
        _ => (None, None),
    };
    let pid = match pid {
        Some(pid) => Some(pid),
        None => {
            let recorded = paths.clone();
            blocking(move || recorded_daemon_pid(&recorded)).await?
        }
    };
    let Some(pid) = pid else {
        return Ok(None);
    };
    Ok(inspect(pid, paths.profile())
        .await?
        .map(|process| (process, stream)))
}

/// Whether the daemon answered the handshake, agreed to stop, and is gone.
async fn ask_to_stop(stream: IpcStream, client: ClientKind, paths: &Paths) -> bool {
    let mut connection = Framed::new(stream, FrameCodec::new());
    match establish::handshake(&mut connection, client).await {
        Ok(Some(_)) => match establish::replace(connection, &paths.socket()).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(code = %error.code, "the background service did not stop when asked");
                false
            }
        },
        Ok(None) | Err(_) => false,
    }
}

async fn inspect(pid: u32, profile: Profile) -> Result<Option<DaemonProcess>, ApiError> {
    blocking(move || DaemonProcess::inspect(pid, profile)).await
}

async fn stop(process: DaemonProcess) -> Result<(), ApiError> {
    let pid = process.pid();
    let stopped = tokio::task::spawn_blocking(move || process.stop(STOP_GRACE))
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?
        .map_err(|error| {
            tracing::warn!(pid, error = %error, "could not stop the background service");
            ApiError::new(
                ErrorCode::Busy,
                format!("could not stop the background service: {error}"),
            )
        })?;
    match stopped {
        Stopped::Killed => tracing::warn!(pid, "killed a background service that did not stop"),
        Stopped::Terminated | Stopped::AlreadyGone => {
            tracing::info!(pid, "the background service stopped")
        }
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?
        .map_err(|error| {
            ApiError::internal(format!(
                "could not look at the background service's process: {error}"
            ))
        })
}
