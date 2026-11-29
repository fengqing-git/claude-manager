use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::Notify;

use crate::mux::wire;

#[derive(Default)]
struct Buffer {
    bytes: VecDeque<u8>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    buffer: Mutex<Buffer>,
    ready: Notify,
}

pub(in crate::mux) struct Sender(Arc<Shared>);
pub(super) struct Receiver(Arc<Shared>);

pub(super) fn channel() -> (Sender, Receiver) {
    let shared = Arc::new(Shared::default());
    (Sender(shared.clone()), Receiver(shared))
}

impl Sender {
    pub(in crate::mux) fn try_send(&self, bytes: Vec<u8>) -> io::Result<()> {
        {
            let mut buffer = self.0.buffer.lock().unwrap_or_else(PoisonError::into_inner);
            if buffer.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if bytes.len() > wire::WINDOW - buffer.bytes.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "management receive buffer exceeded",
                ));
            }
            buffer.bytes.extend(bytes);
        }
        self.0.ready.notify_one();
        Ok(())
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.0
            .buffer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed = true;
        self.0.ready.notify_one();
    }
}

impl Receiver {
    pub(super) async fn recv(&self) -> Option<Vec<u8>> {
        loop {
            let ready = self.0.ready.notified();
            {
                let mut buffer = self.0.buffer.lock().unwrap_or_else(PoisonError::into_inner);
                if !buffer.bytes.is_empty() {
                    let count = buffer.bytes.len().min(wire::LIMIT);
                    return Some(buffer.bytes.drain(..count).collect());
                }
                if buffer.closed {
                    return None;
                }
            }
            ready.await;
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let mut buffer = self.0.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        buffer.closed = true;
        buffer.bytes.clear();
    }
}
