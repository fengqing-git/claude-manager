//! Bytes to Linux, written by a task of their own, so a Linux that stops reading never holds up
//! the session: closing, quitting and opening go on, and once too much is left unwritten the
//! session ends.
//!
//! Two lanes: everything the session says, input included, goes first; the chunks of files
//! being sent wait for a gap, so typing never stalls behind a large upload.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cm_proto::ApiError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::transport::Writer;

/// Unwritten bytes before Linux counts as stuck: a pasted image and more.
const MAX_UNWRITTEN: usize = 64 << 20;
/// File chunks waiting in their lane: the reader stays this far ahead of the writer.
const BULK_DEPTH: usize = 4;

/// What waits in the lane of sent files.
pub(super) enum Bulk {
    Bytes(Vec<u8>),
    /// Says when everything before it was written.
    Written(oneshot::Sender<()>),
}

/// Where the bytes go.
pub(super) trait Sink: Send + 'static {
    fn send(&mut self, bytes: Vec<u8>) -> impl Future<Output = Result<(), ApiError>> + Send;
    fn close(&mut self) -> impl Future<Output = ()> + Send;
}

impl Sink for Writer {
    fn send(&mut self, bytes: Vec<u8>) -> impl Future<Output = Result<(), ApiError>> + Send {
        Writer::send(self, bytes)
    }

    fn close(&mut self) -> impl Future<Output = ()> + Send {
        Writer::close(self)
    }
}

/// Linux has not read what it was sent.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stalled;

pub(super) struct Outbox {
    queue: mpsc::UnboundedSender<Vec<u8>>,
    bulk: mpsc::Sender<Bulk>,
    unwritten: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Outbox {
    pub(super) fn start(mut sink: impl Sink) -> Self {
        let (queue, mut pending) = mpsc::unbounded_channel::<Vec<u8>>();
        let (bulk, mut files) = mpsc::channel::<Bulk>(BULK_DEPTH);
        let unwritten = Arc::new(AtomicUsize::new(0));
        let written = Arc::clone(&unwritten);
        let task = tokio::spawn(async move {
            loop {
                // The session's own messages first; a file chunk only when none wait.
                let sent = tokio::select! {
                    biased;
                    bytes = pending.recv() => match bytes {
                        Some(bytes) => {
                            let len = bytes.len();
                            let sent = sink.send(bytes).await;
                            written.fetch_sub(len, Ordering::Relaxed);
                            sent
                        }
                        None => break,
                    },
                    Some(item) = files.recv() => match item {
                        Bulk::Bytes(bytes) => sink.send(bytes).await,
                        Bulk::Written(done) => {
                            let _ = done.send(());
                            Ok(())
                        }
                    },
                };
                // The stream's own end tells the session.
                if sent.is_err() {
                    return;
                }
            }
            sink.close().await;
        });
        Self {
            queue,
            bulk,
            unwritten,
            task,
        }
    }

    /// The lane of sent files: waits while it is full.
    pub(super) fn bulk(&self) -> mpsc::Sender<Bulk> {
        self.bulk.clone()
    }

    pub(super) fn send(&self, bytes: Vec<u8>) -> Result<(), Stalled> {
        let len = bytes.len();
        let before = self.unwritten.fetch_add(len, Ordering::Relaxed);
        if before + len > MAX_UNWRITTEN {
            return Err(Stalled);
        }
        // A writer that stopped leaves the count up, so the next send says so.
        let _ = self.queue.send(bytes);
        Ok(())
    }

    /// Writes what is left and ends the stream, waiting at most `wait`; then gives up, and
    /// dropping the connection ends the session in Linux anyway.
    pub(super) async fn close(self, wait: Duration) {
        let Self {
            queue, bulk, task, ..
        } = self;
        drop((queue, bulk));
        let abort = task.abort_handle();
        if tokio::time::timeout(wait, task).await.is_err() {
            abort.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Records what it was given; never finishes a write while `is_stuck`.
    #[derive(Clone, Default)]
    struct Recorder {
        written: Arc<Mutex<Vec<Vec<u8>>>>,
        closed: Arc<Mutex<bool>>,
        is_stuck: bool,
    }

    impl Sink for Recorder {
        fn send(&mut self, bytes: Vec<u8>) -> impl Future<Output = Result<(), ApiError>> + Send {
            let written = Arc::clone(&self.written);
            let is_stuck = self.is_stuck;
            async move {
                if is_stuck {
                    std::future::pending::<()>().await;
                }
                written.lock().unwrap().push(bytes);
                Ok(())
            }
        }

        fn close(&mut self) -> impl Future<Output = ()> + Send {
            let closed = Arc::clone(&self.closed);
            async move {
                *closed.lock().unwrap() = true;
            }
        }
    }

    #[tokio::test]
    async fn writes_in_order_then_closes() {
        let recorder = Recorder::default();
        let outbox = Outbox::start(recorder.clone());
        outbox.send(b"one".to_vec()).unwrap();
        outbox.send(b"two".to_vec()).unwrap();
        outbox.close(Duration::from_secs(5)).await;
        assert_eq!(
            *recorder.written.lock().unwrap(),
            [b"one".to_vec(), b"two".to_vec()]
        );
        assert!(*recorder.closed.lock().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_linux_that_stops_reading_stalls_the_outbox_not_the_session() {
        let recorder = Recorder {
            is_stuck: true,
            ..Recorder::default()
        };
        let outbox = Outbox::start(recorder.clone());
        let chunk = vec![0; 1 << 20];
        let mut sent = 0;
        while outbox.send(chunk.clone()).is_ok() {
            sent += 1;
            assert!(sent <= 64, "never stalls");
        }
        assert_eq!(outbox.send(chunk.clone()), Err(Stalled), "stays stalled");
        // Closing does not wait on the stuck write beyond its limit.
        outbox.close(Duration::from_secs(1)).await;
        assert!(recorder.written.lock().unwrap().is_empty());
    }

    /// Lets one write through at a time, each once released.
    #[derive(Clone)]
    struct Gate {
        written: Arc<Mutex<Vec<Vec<u8>>>>,
        release: Arc<tokio::sync::Semaphore>,
    }

    impl Sink for Gate {
        fn send(&mut self, bytes: Vec<u8>) -> impl Future<Output = Result<(), ApiError>> + Send {
            let written = Arc::clone(&self.written);
            let release = Arc::clone(&self.release);
            async move {
                release.acquire().await.unwrap().forget();
                written.lock().unwrap().push(bytes);
                Ok(())
            }
        }

        async fn close(&mut self) {}
    }

    #[tokio::test]
    async fn puts_input_ahead_of_file_chunks() {
        let gate = Gate {
            written: Arc::default(),
            release: Arc::new(tokio::sync::Semaphore::new(0)),
        };
        let outbox = Outbox::start(gate.clone());
        let bulk = outbox.bulk();
        bulk.send(Bulk::Bytes(b"chunk 1".to_vec())).await.unwrap();
        // The writer holds chunk 1 until released; more chunks and a key queue up behind it.
        tokio::task::yield_now().await;
        bulk.send(Bulk::Bytes(b"chunk 2".to_vec())).await.unwrap();
        bulk.send(Bulk::Bytes(b"chunk 3".to_vec())).await.unwrap();
        let (done, written) = oneshot::channel();
        bulk.send(Bulk::Written(done)).await.unwrap();
        outbox.send(b"key".to_vec()).unwrap();
        gate.release.add_permits(4);
        written.await.unwrap();
        let order = gate.written.lock().unwrap().clone();
        assert_eq!(
            order,
            [
                b"chunk 1".to_vec(),
                b"key".to_vec(),
                b"chunk 2".to_vec(),
                b"chunk 3".to_vec()
            ]
        );
        outbox.close(Duration::from_secs(5)).await;
    }
}
