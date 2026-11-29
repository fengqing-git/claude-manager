//! A background service that runs while a launch was refused outside the Applications folder
//! belongs to another copy, most likely the one in Applications that moving replaces. It must
//! be gone before that copy is swapped (under a running service it loses Keychain access),
//! and its accounts stop only once the person agreed. One that can't be reached is never
//! swapped under: moving is refused instead.

use std::time::Duration;

use cm_client::{Client, ConnectOptions, DaemonProcess, Paths, find_daemon};
use cm_proto::{ApiError, ClientKind, ErrorCode, ShutdownParams, method};

use super::gate::GateService;

/// Connecting and the handshake take at most this long before the service counts as not
/// answering.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// A service of another version stops its accounts when signalled: forced after 15 seconds
/// (25 while Claude Desktop is open), then up to 5 seconds for the forced stop.
const STOP_GRACE: Duration = Duration::from_secs(45);

/// The background service holding the data folder, as a refused launch finds it.
pub(super) enum Found {
    None,
    /// It answers: its accounts can be counted, and it stops when asked.
    Answering {
        client: Client,
        accounts: usize,
    },
    /// It speaks another protocol version, verified as this app's own `cm-daemon` run by this
    /// person: it stops on a signal, as it would when asked.
    OtherVersion(DaemonProcess),
    /// Something holds the folder but doesn't answer, or can't be verified.
    Unreachable,
}

impl Found {
    pub(super) fn view(&self) -> GateService {
        match self {
            Self::None => GateService::None,
            Self::Answering { accounts, .. } => GateService::Running {
                accounts: Some(*accounts),
            },
            Self::OtherVersion(_) => GateService::Running { accounts: None },
            Self::Unreachable => GateService::Unreachable,
        }
    }

    /// Stops the service with its accounts; the process to wait for before swapping.
    pub(super) async fn stop(self) -> Result<Option<u32>, ApiError> {
        match self {
            Self::None => Ok(None),
            Self::Answering { client, .. } => {
                let pid = client.welcome().pid;
                tracing::info!(
                    pid,
                    "stopping the other copy's background service before moving"
                );
                client
                    .call::<method::SystemShutdown>(ShutdownParams { force: true })
                    .await
                    .map_err(|error| unreachable(&error.message))?;
                Ok(Some(pid))
            }
            Self::OtherVersion(process) => {
                let pid = process.pid();
                tracing::info!(
                    pid,
                    "stopping a background service of another version before moving"
                );
                tokio::task::spawn_blocking(move || process.stop(STOP_GRACE))
                    .await
                    .map_err(|error| unreachable(&error.to_string()))?
                    .map_err(|error| unreachable(&error.to_string()))?;
                Ok(Some(pid))
            }
            Self::Unreachable => Err(unreachable("it does not answer")),
        }
    }
}

/// Looks for the background service of this data folder without starting or replacing one.
pub(super) async fn find() -> Result<Found, ApiError> {
    let paths = Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
    let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
    match tokio::time::timeout(CONNECT_WAIT, Client::connect(&options)).await {
        Ok(Ok(client)) => {
            let Ok(views) = client.call::<method::InstanceList>(()).await else {
                return Ok(Found::Unreachable);
            };
            let accounts = views
                .iter()
                .filter(|view| view.status.state.is_active())
                .count();
            Ok(Found::Answering { client, accounts })
        }
        Ok(Err(error)) if error.code == ErrorCode::IncompatibleVersion => {
            Ok(match find_daemon(&paths).await {
                Ok(Some(process)) if process.is_verified() => Found::OtherVersion(process),
                _ => Found::Unreachable,
            })
        }
        _ => Ok(match find_daemon(&paths).await {
            Ok(None) => Found::None,
            Ok(Some(_)) | Err(_) => Found::Unreachable,
        }),
    }
}

/// Moving is refused: the copy it would replace still has a background service this launch
/// can't stop.
pub(super) fn unreachable(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::AppMoveFailed,
        format!(
            "the app could not move to the Applications folder: Claude Manager's background service is running and could not be stopped ({detail})"
        ),
    )
    .with_param("reason", "service_unreachable")
    .with_param("detail", detail)
}
