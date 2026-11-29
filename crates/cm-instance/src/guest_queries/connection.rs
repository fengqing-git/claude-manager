//! One running query helper: requests go out as whole frames, replies are matched to them by
//! id, and the first sign of trouble ends it for everyone waiting.
//!
//! Every open request carries its deadline, and the reader ends the helper once any of them
//! passes, even when its caller already gave up: a helper that hangs is never asked again.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, Output, SessionEvent};
use parking_lot::Mutex;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::frame::{self, Malformed, Query, ReplyReader};

/// More than the daemon ever asks at once (the open check and a listing); more waits for no
/// one and runs the one-shot command.
pub(crate) const MAX_PENDING: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Failure {
    #[error("too many requests at once")]
    Busy,
    #[error("the helper has ended")]
    Ended,
}

/// Why a helper ended other than being let go.
#[derive(Debug)]
pub(crate) enum End {
    Overdue,
    Malformed(Malformed),
    Exited(ExitStatus),
    OutputClosed,
    Unwritable,
}

impl fmt::Display for End {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overdue => formatter.write_str("a request took longer than its timeout"),
            Self::Malformed(problem) => write!(formatter, "it sent {problem}"),
            Self::Exited(status) => write!(formatter, "it exited ({status:?})"),
            Self::OutputClosed => formatter.write_str("its output closed"),
            Self::Unwritable => formatter.write_str("a request could not be sent"),
        }
    }
}

/// After a helper failed, questions go to the one-shot commands for this long before another
/// helper is started: one that cannot run costs a failed start a minute, not one a question.
pub(crate) const REST: Duration = Duration::from_secs(60);

/// What the helpers of one machine went through.
#[derive(Default)]
pub(crate) struct Health {
    /// Whether one already said why it ended; later ones only log at debug, so a helper that
    /// cannot run does not fill the log.
    has_reported: AtomicBool,
    failed_at: Mutex<Option<Instant>>,
}

impl Health {
    /// A helper failed: says why, and keeps the next one from starting for a while.
    pub(crate) fn failed(&self, reason: &dyn fmt::Display) {
        *self.failed_at.lock() = Some(Instant::now());
        if self.has_reported.swap(true, Ordering::Relaxed) {
            tracing::debug!(%reason, "the conversation query helper ended");
        } else {
            tracing::info!(
                %reason,
                "the conversation query helper ended; asking with one-shot commands until the next one starts"
            );
        }
    }

    /// Whether a helper failed too recently for another to start.
    pub(crate) fn is_resting(&self) -> bool {
        self.failed_at.lock().is_some_and(|at| at.elapsed() < REST)
    }
}

/// The end of one helper, shared by its reader, its writer and its callers.
#[derive(Clone)]
pub(crate) struct Life {
    ended: CancellationToken,
    health: Arc<Health>,
}

impl Life {
    pub(crate) fn new(ended: CancellationToken, health: Arc<Health>) -> Self {
        Self { ended, health }
    }

    pub(crate) fn is_ended(&self) -> bool {
        self.ended.is_cancelled()
    }

    pub(crate) async fn ended(&self) {
        self.ended.cancelled().await;
    }

    pub(crate) fn fail(&self, end: &End) {
        if self.is_ended() {
            return;
        }
        self.health.failed(end);
        self.ended.cancel();
    }

    fn let_go(&self) {
        self.ended.cancel();
    }
}

struct Pending {
    limit: usize,
    deadline: Instant,
    reply: oneshot::Sender<Output>,
}

#[derive(Default)]
struct Shared {
    pending: Mutex<HashMap<u64, Pending>>,
    /// Wakes the reader to watch a new request's deadline.
    added: Notify,
}

impl Shared {
    fn earliest_deadline(&self) -> Option<Instant> {
        self.pending
            .lock()
            .values()
            .map(|pending| pending.deadline)
            .min()
    }

    fn deliver(&self, replies: &mut ReplyReader, data: &[u8]) -> Result<(), Malformed> {
        replies.push(data);
        while let Some(reply) =
            replies.next(|id| self.pending.lock().get(&id).map(|pending| pending.limit))?
        {
            if let Some(pending) = self.pending.lock().remove(&reply.id) {
                // Its caller may have given up meanwhile.
                let _ = pending.reply.send(reply.output);
            }
        }
        Ok(())
    }
}

pub(crate) struct Connection {
    /// Whole frames, in order, for whoever writes to the helper's stdin; it has room for the
    /// sources and every open request, so sending never waits.
    frames: mpsc::Sender<Bytes>,
    shared: Arc<Shared>,
    life: Life,
    next_id: AtomicU64,
}

impl Connection {
    /// Reads the helper's `events` until it ends; returns the frames to write to its stdin.
    pub(crate) fn new(
        events: mpsc::Receiver<SessionEvent>,
        life: Life,
    ) -> (Self, mpsc::Receiver<Bytes>) {
        let (frames, outgoing) = mpsc::channel(MAX_PENDING + 1);
        let shared = Arc::new(Shared::default());
        tokio::spawn(read(events, Arc::clone(&shared), life.clone()));
        let connection = Self {
            frames,
            shared,
            life,
            next_id: AtomicU64::new(1),
        };
        (connection, outgoing)
    }

    pub(crate) fn is_ended(&self) -> bool {
        self.life.is_ended()
    }

    pub(crate) fn fail(&self, end: &End) {
        self.life.fail(end);
    }

    /// The first frame: the scripts the helper runs.
    pub(crate) fn send_sources(&self, frame: Bytes) {
        if self.frames.try_send(frame).is_err() {
            self.life.fail(&End::Unwritable);
        }
    }

    /// The helper's answer to `query`; whoever calls it bounds the wait by `deadline` as well.
    pub(crate) async fn ask(
        &self,
        query: Query,
        input: &[u8],
        limit: usize,
        deadline: Instant,
    ) -> Result<Output, Failure> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        {
            let mut pending = self.shared.pending.lock();
            // Checked under the lock the reader clears once it ended.
            if self.is_ended() {
                return Err(Failure::Ended);
            }
            if pending.len() >= MAX_PENDING {
                return Err(Failure::Busy);
            }
            pending.insert(
                id,
                Pending {
                    limit,
                    deadline,
                    reply,
                },
            );
        }
        self.shared.added.notify_one();
        if self
            .frames
            .try_send(frame::request(id, query, limit, input))
            .is_err()
        {
            self.life.fail(&End::Unwritable);
            return Err(Failure::Ended);
        }
        answer.await.map_err(|_| Failure::Ended)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.life.let_go();
    }
}

async fn read(mut events: mpsc::Receiver<SessionEvent>, shared: Arc<Shared>, life: Life) {
    let mut replies = ReplyReader::default();
    loop {
        let deadline = shared.earliest_deadline();
        let overdue = async move {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        let end = tokio::select! {
            () = life.ended() => break,
            () = overdue => End::Overdue,
            () = shared.added.notified() => continue,
            event = events.recv() => match event {
                Some(SessionEvent::Stdout(data)) => match shared.deliver(&mut replies, &data) {
                    Ok(()) => continue,
                    Err(problem) => End::Malformed(problem),
                },
                Some(SessionEvent::Exit(status)) => End::Exited(status),
                // Without stdout no reply can come.
                Some(SessionEvent::Eof) | None => End::OutputClosed,
                Some(_) => continue,
            },
        };
        life.fail(&end);
        break;
    }
    life.let_go();
    // Callers still waiting see the helper is gone; dropping `events` closes its channel.
    shared.pending.lock().clear();
}
