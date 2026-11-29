//! What a viewer is sent, queued by the session's keeper and written by the viewer's own task,
//! so a slow window never holds up a program. Output counts against the queue's bound;
//! control messages do not.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bytes::Bytes;
use cm_proto::{ApiError, ChatHostDetachReason, ExitStatus, StreamEvent, TtySize};
use tokio::sync::{Notify, mpsc};

/// A terminal viewer's queue; the keeper stops reading the program's output while it is full.
pub(crate) const TERMINAL_QUEUE_BYTES: usize = 1024 * 1024;
/// A bridge viewer further behind than this is let go.
pub(crate) const BRIDGE_LAG_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub(crate) enum Item {
    Data(Bytes),
    Stderr(Bytes),
    Resize(TtySize),
    Event(StreamEvent),
    /// The last items: the writer sends them and closes the stream.
    Exit(ExitStatus),
    Error(ApiError),
    Detached(ChatHostDetachReason),
}

impl Item {
    fn queued_bytes(&self) -> usize {
        match self {
            Self::Data(bytes) | Self::Stderr(bytes) => bytes.len(),
            _ => 0,
        }
    }

    pub(crate) fn is_last(&self) -> bool {
        matches!(self, Self::Exit(_) | Self::Error(_) | Self::Detached(_))
    }
}

/// Output waiting for the viewer's writer.
#[derive(Debug, Default)]
pub(crate) struct Queued {
    bytes: AtomicUsize,
    is_closed: AtomicBool,
    /// Told whenever the writer sent output, or the viewer went.
    pub(crate) drained: Notify,
}

impl Queued {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes.load(Ordering::Acquire)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Acquire)
    }

    pub(crate) fn sent(&self, bytes: usize) {
        self.bytes.fetch_sub(bytes, Ordering::AcqRel);
        self.drained.notify_one();
    }

    pub(crate) fn close(&self) {
        self.is_closed.store(true, Ordering::Release);
        self.drained.notify_one();
    }
}

/// The keeper's end of a viewer's queue.
#[derive(Debug, Clone)]
pub(crate) struct Outbox {
    items: mpsc::UnboundedSender<Item>,
    queued: Arc<Queued>,
}

impl Outbox {
    pub(crate) fn new() -> (Self, mpsc::UnboundedReceiver<Item>) {
        let (items, receiver) = mpsc::unbounded_channel();
        let queued = Arc::new(Queued::default());
        (Self { items, queued }, receiver)
    }

    pub(crate) fn queued(&self) -> Arc<Queued> {
        Arc::clone(&self.queued)
    }

    /// Queues `item`, and says how much output waits now.
    pub(crate) fn push(&self, item: Item) -> usize {
        let bytes = item.queued_bytes();
        let is_last = item.is_last();
        let total = self.queued.bytes.fetch_add(bytes, Ordering::AcqRel) + bytes;
        if self.items.send(item).is_err() {
            // The writer is gone; nothing it would have sent counts.
            self.queued.sent(bytes);
        }
        if is_last {
            self.queued.close();
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_counts_until_it_is_sent() {
        let (outbox, mut items) = Outbox::new();
        let queued = outbox.queued();
        assert_eq!(outbox.push(Item::Data(Bytes::from_static(b"abc"))), 3);
        assert_eq!(outbox.push(Item::Resize(TtySize { cols: 1, rows: 1 })), 3);
        assert_eq!(outbox.push(Item::Stderr(Bytes::from_static(b"de"))), 5);
        assert!(matches!(items.try_recv(), Ok(Item::Data(_))));
        queued.sent(3);
        assert_eq!(queued.bytes(), 2);
        assert!(!queued.is_closed());
        outbox.push(Item::Detached(ChatHostDetachReason::Lagged));
        assert!(queued.is_closed());
        drop(items);
        outbox.push(Item::Data(Bytes::from_static(b"lost")));
        assert_eq!(queued.bytes(), 2, "output nobody will send is not counted");
    }
}
