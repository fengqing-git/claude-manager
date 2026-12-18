//! Where a granted session takes connections: an endpoint of its own on this computer, there
//! only while the session is, and only for the program of the plugin that asked. Whoever comes
//! through is served as the app would be, within `policy`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_platform::ProcessIdentity;
use cm_platform::ipc::{self, Listener, Stream};
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use super::Grants;
use super::ports::Ports;

/// Pause after a failed accept, such as when out of file descriptors.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Dropped, it takes no more connections and goes.
pub(super) struct Endpoint {
    address: String,
    /// The listening, and the serving of every connection it took.
    tasks: TaskTracker,
    _listening: DropGuard,
}

impl Endpoint {
    pub(super) fn open(path: PathBuf, door: Door) -> io::Result<Self> {
        let address = ipc::address(&path)?;
        let listener = Listener::bind(&path)?;
        let stop = CancellationToken::new();
        let tasks = TaskTracker::new();
        tasks.spawn(listen(listener, path, door, stop.clone(), tasks.clone()));
        tasks.close();
        Ok(Self {
            address,
            tasks,
            _listening: stop.drop_guard(),
        })
    }

    /// What the plugin connects to, as it is.
    pub(super) fn address(&self) -> &str {
        &self.address
    }

    /// Empty once the endpoint is gone and nobody is served through it any more.
    pub(super) fn tasks(&self) -> TaskTracker {
        self.tasks.clone()
    }
}

/// Who is let in, and to what.
pub(super) struct Door {
    pub(super) grants: Arc<Grants>,
    pub(super) ports: Arc<dyn Ports>,
    pub(super) id: Uuid,
    /// The program whose connections alone are taken.
    pub(super) program: ProcessIdentity,
}

async fn listen(
    listener: Listener,
    path: PathBuf,
    door: Door,
    stop: CancellationToken,
    tasks: TaskTracker,
) {
    loop {
        let accepted = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok(stream) => door.open(stream, &tasks),
            Err(error) => {
                tracing::warn!(%error, "a granted session could not take a connection");
                tokio::select! {
                    () = stop.cancelled() => break,
                    () = tokio::time::sleep(ACCEPT_BACKOFF) => {}
                }
            }
        }
    }
    drop(listener);
    remove(&path);
}

impl Door {
    /// Serves `stream` when it is the plugin's program's and the session still takes it;
    /// otherwise it closes without a word.
    fn open(&self, stream: Stream, tasks: &TaskTracker) {
        match is_from(&stream, &self.program) {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(grant = %self.id, "another program tried a granted session's endpoint");
                return;
            }
            Err(error) => {
                tracing::debug!(%error, grant = %self.id, "a connection's program is unknown");
                return;
            }
        }
        if let Some(session) = self.grants.connect(self.id, &stream) {
            let ports = Arc::clone(&self.ports);
            tasks.spawn(async move { ports.serve(stream, session).await });
        }
    }
}

/// Whether the other end is `program` itself: the same process, started at the same moment from
/// the same file.
fn is_from(stream: &Stream, program: &ProcessIdentity) -> io::Result<bool> {
    let pid = ipc::peer_process_id(stream)?;
    if pid != program.pid {
        return Ok(false);
    }
    Ok(ProcessIdentity::of(pid)?.is_some_and(|peer| peer.is_same_process(program)))
}

/// A socket's file stays behind its listener; a pipe's name goes with it.
fn remove(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "a granted session's endpoint could not be removed");
    }
}

#[cfg(test)]
#[cfg(unix)]
#[path = "endpoint_tests.rs"]
mod tests;
