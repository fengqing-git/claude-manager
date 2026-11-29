//! In-process frame links for tests.

use std::io;

use async_trait::async_trait;
use tokio::sync::mpsc;

use super::{Frame, FrameLink, FrameSink, FrameSource};

const CAPACITY: usize = 1024;

impl FrameLink {
    /// Two connected links: frames sent on one are received on the other.
    pub fn memory_pair(mtu: u16) -> (Self, Self) {
        let (a_tx, b_rx) = mpsc::channel(CAPACITY);
        let (b_tx, a_rx) = mpsc::channel(CAPACITY);
        let link = |rx, tx| Self {
            source: Box::new(MemorySource(rx)),
            sink: Box::new(MemorySink(tx)),
            mtu,
        };
        (link(a_rx, a_tx), link(b_rx, b_tx))
    }
}

struct MemorySource(mpsc::Receiver<Frame>);

#[async_trait]
impl FrameSource for MemorySource {
    async fn recv(&mut self) -> io::Result<Frame> {
        self.0
            .recv()
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "memory link closed"))
    }
}

struct MemorySink(mpsc::Sender<Frame>);

#[async_trait]
impl FrameSink for MemorySink {
    async fn send(&mut self, frame: Frame) -> io::Result<()> {
        self.0
            .send(frame)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "memory link closed"))
    }
}
