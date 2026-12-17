//! A linked window: this program as a window onto a daemon that one of this computer's plugins
//! leads to (`docs/desktop.md`). This computer's own daemon hands the window over, once, and
//! says where that other daemon answers. Every connection from then on goes there and nowhere
//! else, and only to the plugin's own program.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use bytes::Bytes;
use cm_platform::Paths;
use cm_platform::ipc::{self, Stream as IpcStream};
use cm_proto::method::PluginLinkedWindow;
use cm_proto::{ApiError, ClientKind, ErrorCode, LinkedWindow, LinkedWindowTarget};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::establish::{self, unreachable};
use crate::stream::SessionControl;
use crate::wire::{self, Incoming};

/// Windows: a pipe whose instances are all taken for the moment is tried again for this long.
const BUSY_PATIENCE: Duration = Duration::from_secs(2);
const BUSY_INTERVAL: Duration = Duration::from_millis(50);
/// How long saying that the person closed the window may take.
const CLOSE_PATIENCE: Duration = Duration::from_secs(1);

struct Endpoint {
    socket: PathBuf,
    /// The plugin's program, which alone may answer there.
    server: u32,
}

static ENDPOINT: OnceLock<Endpoint> = OnceLock::new();

/// The window this program took over. To this computer's daemon, and to the plugin, it is open
/// for as long as this lives.
pub struct HeldLinkedWindow {
    window: LinkedWindow,
    control: SessionControl,
    end: mpsc::Receiver<End>,
}

impl HeldLinkedWindow {
    pub fn window(&self) -> &LinkedWindow {
        &self.window
    }

    /// Waits until this computer's daemon ends the window, or is gone itself. Cancel-safe.
    pub async fn ended(&mut self) {
        while self.end.recv().await.is_some() {}
    }

    /// Says that the person closed the window; without it, the window counts as lost.
    pub async fn close(mut self) {
        let _ = tokio::time::timeout(CLOSE_PATIENCE, async {
            if self.control.close().await.is_ok() {
                self.ended().await;
            }
        })
        .await;
    }
}

/// The daemon has nothing to say on the window's connection: only its end counts.
struct End;

impl Incoming for End {
    type Message = Value;

    fn output(_: Bytes) -> Self {
        Self
    }

    fn errors(_: Bytes) -> Self {
        Self
    }

    fn message(_: Value) -> Option<Self> {
        None
    }

    fn failed(_: ApiError) -> Self {
        Self
    }

    fn is_last(&self) -> bool {
        true
    }
}

/// Takes the window `id` over from this computer's own daemon, which must be running: none is
/// started. From then on [`crate::ConnectOptions::from_env`] leads to the window's endpoint. Only once
/// in a program, after [`cm_platform::enter_linked_window`].
pub async fn take_linked_window(id: &str) -> Result<HeldLinkedWindow, ApiError> {
    if !cm_platform::is_linked_window() || ENDPOINT.get().is_some() {
        return Err(ApiError::internal(
            "this program is not a linked window without a daemon yet",
        ));
    }
    let paths = Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
    let stream = ipc::connect(&paths.socket())
        .await
        .map_err(|error| unreachable(&error))?;
    let connection = establish::greet(stream, ClientKind::Cli).await?;
    let target = LinkedWindowTarget { id: id.to_owned() };
    let (window, control, end) =
        wire::open_on::<PluginLinkedWindow, End>(connection, target).await?;
    let endpoint = Endpoint {
        socket: PathBuf::from(&window.endpoint),
        server: window.server_pid,
    };
    if ENDPOINT.set(endpoint).is_err() {
        return Err(ApiError::internal("this program took a window over before"));
    }
    Ok(HeldLinkedWindow {
        window,
        control,
        end,
    })
}

/// The socket every connection of a linked window goes to.
pub(crate) fn socket() -> Result<PathBuf, ApiError> {
    ENDPOINT
        .get()
        .map(|endpoint| endpoint.socket.clone())
        .ok_or_else(|| ApiError::internal("the linked window has not been taken over yet"))
}

/// A connection to the window's endpoint. Any other `socket` is refused, whoever asked for it:
/// this computer's daemon and the plugins' are not for what the window shows.
pub(crate) async fn connect(socket: &Path) -> Result<IpcStream, ApiError> {
    let endpoint = ENDPOINT
        .get()
        .filter(|endpoint| endpoint.socket == socket)
        .ok_or_else(|| refused("a linked window connects to its own endpoint only"))?;
    let deadline = Instant::now() + BUSY_PATIENCE;
    let stream = loop {
        match ipc::connect(&endpoint.socket).await {
            Ok(stream) => break stream,
            Err(error) if establish::is_busy(&error) && Instant::now() < deadline => {
                tokio::time::sleep(BUSY_INTERVAL).await;
            }
            Err(error) => return Err(unreachable(&error)),
        }
    };
    check_server(&stream, endpoint.server)?;
    Ok(stream)
}

fn check_server(stream: &IpcStream, expected: u32) -> Result<(), ApiError> {
    match ipc::peer_process_id(stream) {
        Ok(server) if server == expected => Ok(()),
        Ok(_) => Err(refused(
            "another program answers at the linked window's endpoint",
        )),
        Err(error) => Err(unreachable(&error)),
    }
}

fn refused(message: &str) -> ApiError {
    ApiError::new(ErrorCode::Disconnected, message)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_plugins_program_may_answer() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("w3c91e0");
        let _listener = ipc::Listener::bind(&socket).unwrap();
        let stream = ipc::connect(&socket).await.unwrap();
        assert!(check_server(&stream, std::process::id()).is_ok());
        let error = check_server(&stream, std::process::id() + 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::Disconnected);
    }

    #[tokio::test]
    async fn reaches_nothing_before_a_window_is_taken_over() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("cm.sock");
        let _listener = ipc::Listener::bind(&socket).unwrap();
        assert!(connect(&socket).await.is_err());
        assert!(super::socket().is_err());
        // An ordinary program is no linked window.
        assert!(take_linked_window("0").await.is_err());
    }
}
