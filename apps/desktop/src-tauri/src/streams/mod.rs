//! Streams a window opens on connections of their own: terminal sessions, log tails, and
//! viewers of the conversations the daemon runs. Each runs as a task addressed by a numeric
//! handle; output reaches the window through a Channel, raw bytes as ArrayBuffers and control
//! messages as JSON. A stream belongs to the window that opened it: only that window can use
//! or close it, and it ends when that window's page reloads or the window goes away. A
//! session the daemon holds for a chat host is then only left, its program running; only the
//! window's own close ends it.

pub(crate) mod chat;
mod flow;
pub(crate) mod logs;
pub(crate) mod terminal;

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cm_proto::{ApiError, ErrorCode};
use serde::Serialize;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::mpsc;

use self::chat::ChatWatches;
use self::logs::LogTails;
use self::terminal::Terminals;

/// Commands queued for one stream before the window has to wait.
const INPUT_DEPTH: usize = 256;

/// Open streams of one kind, by handle.
pub(crate) struct Registry<I> {
    next: AtomicU32,
    limit: usize,
    open: Arc<Mutex<HashMap<u32, Stream<I>>>>,
}

struct Stream<I> {
    /// The label of the window that opened it.
    owner: String,
    sender: mpsc::Sender<I>,
    leave: Arc<OnceLock<Leave>>,
}

/// How the window let go of a stream, once its input queue is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leave {
    /// The window closed it.
    Close,
    /// The window detached from it, leaving a held session's program running.
    Detach,
    /// The window's page went away: it reloaded, the window closed, or the app quits.
    Gone,
}

/// Tells a stream's task how its window let go of it.
#[derive(Debug, Clone)]
pub(crate) struct Departure(Arc<OnceLock<Leave>>);

impl Departure {
    /// Meaningful once the input queue is closed.
    pub(crate) fn leave(&self) -> Leave {
        self.0.get().copied().unwrap_or(Leave::Gone)
    }
}

impl<I: Send + 'static> Registry<I> {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            next: AtomicU32::new(1),
            limit,
            open: Arc::default(),
        }
    }

    /// Starts `run` with the stream's input queue on the current runtime, on behalf of the
    /// window `owner`; the handle is freed when it returns.
    pub(crate) fn open<F>(
        &self,
        owner: &str,
        run: impl FnOnce(mpsc::Receiver<I>, Departure) -> F,
    ) -> Result<u32, ApiError>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel(INPUT_DEPTH);
        let leave = Arc::new(OnceLock::new());
        let departure = Departure(Arc::clone(&leave));
        let handle = {
            let mut open = lock(&self.open);
            if open.len() >= self.limit {
                return Err(ApiError::new(
                    ErrorCode::Busy,
                    format!("at most {} streams of this kind can be open", self.limit),
                ));
            }
            let handle = self.next.fetch_add(1, Ordering::Relaxed);
            let stream = Stream {
                owner: owner.to_owned(),
                sender,
                leave,
            };
            open.insert(handle, stream);
            handle
        };
        let task = run(receiver, departure);
        let open = Arc::clone(&self.open);
        tokio::spawn(async move {
            task.await;
            lock(&open).remove(&handle);
        });
        Ok(handle)
    }

    /// Queues `input` for a stream of `owner`, waiting while the stream is busy so pressure
    /// reaches the window. Another window's stream is as good as gone.
    pub(crate) async fn send(&self, owner: &str, handle: u32, input: I) -> Result<(), ApiError> {
        let sender = lock(&self.open)
            .get(&handle)
            .filter(|stream| stream.owner == owner)
            .map(|stream| stream.sender.clone());
        match sender {
            Some(sender) => sender.send(input).await.map_err(|_closed| ended(handle)),
            None => Err(ended(handle)),
        }
    }

    /// Ends a stream of `owner` as `leave` says: its task sees the input queue close.
    pub(crate) fn close(&self, owner: &str, handle: u32, leave: Leave) {
        let mut open = lock(&self.open);
        if let Some(stream) = open.get(&handle).filter(|stream| stream.owner == owner) {
            // Set before the queue closes, so the task reads it once it sees the end.
            let _ = stream.leave.set(leave);
            open.remove(&handle);
        }
    }

    /// Ends every stream of this kind that `owner` opened, as gone; returns how many there
    /// were.
    pub(crate) fn close_owned_by(&self, owner: &str) -> usize {
        let mut open = lock(&self.open);
        let before = open.len();
        open.retain(|_, stream| stream.owner != owner);
        before - open.len()
    }
}

/// Ends every terminal session, log tail and chat viewer of the window `owner`. A page that
/// reloads, or a window that closes, has lost the views they fed, and their output would
/// otherwise pile up unacknowledged. Other windows keep theirs, the programs of sessions
/// held for chat hosts go on, and the daemon lets the viewers go.
pub(crate) fn close_window_streams<R: Runtime>(app: &AppHandle<R>, owner: &str) {
    let terminals = app
        .try_state::<Terminals>()
        .map_or(0, |open| open.close_owned_by(owner));
    let tails = app
        .try_state::<LogTails>()
        .map_or(0, |open| open.close_owned_by(owner));
    let viewers = app
        .try_state::<ChatWatches>()
        .map_or(0, |open| open.close_owned_by(owner));
    if terminals + tails + viewers > 0 {
        tracing::info!(
            window = owner,
            terminals,
            tails,
            viewers,
            "the window's page went away; closed its streams"
        );
    }
}

fn ended(handle: u32) -> ApiError {
    ApiError::not_found("stream", handle)
}

/// Sends a control message; false once the window is gone.
pub(crate) fn send_json(channel: &Channel<InvokeResponseBody>, message: &impl Serialize) -> bool {
    match serde_json::to_string(message) {
        Ok(json) => channel.send(InvokeResponseBody::Json(json)).is_ok(),
        Err(error) => {
            tracing::error!(%error, "could not encode a stream message");
            true
        }
    }
}

/// Sends output as an ArrayBuffer; false once the window is gone.
pub(crate) fn send_bytes(channel: &Channel<InvokeResponseBody>, bytes: Vec<u8>) -> bool {
    channel.send(InvokeResponseBody::Raw(bytes)).is_ok()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The map stays consistent even if a holder panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frees_a_handle_when_its_stream_ends() {
        let registry: Registry<u8> = Registry::new(1);
        let (finish, finished) = tokio::sync::oneshot::channel::<()>();
        let handle = registry
            .open("main", |mut inputs, _| async move {
                let _ = inputs.recv().await;
                let _ = finish.send(());
            })
            .unwrap();
        assert_eq!(
            registry.open("main", |_, _| async {}).unwrap_err().code,
            ErrorCode::Busy
        );
        registry.send("main", handle, 1).await.unwrap();
        finished.await.unwrap();
        tokio::task::yield_now().await;
        for _ in 0..100 {
            if lock(&registry.open).is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(lock(&registry.open).is_empty());
        assert_eq!(
            registry.send("main", handle, 2).await.unwrap_err().code,
            ErrorCode::NotFound
        );
    }

    #[tokio::test]
    async fn a_reloading_window_ends_only_its_own_streams() {
        let registry: Registry<u8> = Registry::new(4);
        let (finished, mut endings) = mpsc::channel::<&'static str>(4);
        let mut handles = Vec::new();
        for owner in ["main", "main", "settings"] {
            let finished = finished.clone();
            let handle = registry
                .open(owner, move |mut inputs, _| async move {
                    while inputs.recv().await.is_some() {}
                    let _ = finished.send(owner).await;
                })
                .unwrap();
            handles.push(handle);
        }
        assert_eq!(registry.close_owned_by("main"), 2);
        for _ in 0..2 {
            assert_eq!(endings.recv().await.unwrap(), "main");
        }
        assert_eq!(registry.close_owned_by("main"), 0);
        assert!(registry.send("settings", handles[2], 7).await.is_ok());
        assert_eq!(registry.close_owned_by("settings"), 1);
        assert_eq!(endings.recv().await.unwrap(), "settings");
    }

    #[tokio::test]
    async fn a_window_cannot_use_or_close_another_windows_stream() {
        let registry: Registry<u8> = Registry::new(2);
        let (received, mut inputs_seen) = mpsc::channel::<u8>(4);
        let handle = registry
            .open("main", move |mut inputs, _| async move {
                while let Some(input) = inputs.recv().await {
                    let _ = received.send(input).await;
                }
            })
            .unwrap();
        assert_eq!(
            registry.send("settings", handle, 1).await.unwrap_err().code,
            ErrorCode::NotFound
        );
        registry.close("settings", handle, Leave::Close);
        registry.send("main", handle, 2).await.unwrap();
        assert_eq!(inputs_seen.recv().await, Some(2));
        registry.close("main", handle, Leave::Close);
        assert_eq!(inputs_seen.recv().await, None);
    }

    #[tokio::test]
    async fn a_stream_learns_how_its_window_let_go() {
        let registry: Registry<u8> = Registry::new(4);
        let (told, mut leaves) = mpsc::channel::<Leave>(4);
        let mut handles = Vec::new();
        for _ in 0..3 {
            let told = told.clone();
            let handle = registry
                .open("main", move |mut inputs, departure| async move {
                    while inputs.recv().await.is_some() {}
                    let _ = told.send(departure.leave()).await;
                })
                .unwrap();
            handles.push(handle);
        }
        registry.close("main", handles[0], Leave::Detach);
        assert_eq!(leaves.recv().await, Some(Leave::Detach));
        registry.close("main", handles[1], Leave::Close);
        assert_eq!(leaves.recv().await, Some(Leave::Close));
        // A reloading page closes what is left without saying how.
        assert_eq!(registry.close_owned_by("main"), 1);
        assert_eq!(leaves.recv().await, Some(Leave::Gone));
    }
}
