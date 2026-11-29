//! Reader and writer tasks that move frames between a link and its runner's queues.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::sync::mpsc;
use tokio::task::{JoinError, JoinHandle};

use super::{Frame, FrameLink, FrameSink, FrameSource};
use crate::stats::Stats;

const QUEUE_FRAMES: usize = 1024;

/// The runner's side of a link. Dropping it stops both pumps and closes the link.
pub(crate) struct Pumps {
    pub(crate) from_guest: mpsc::Receiver<Frame>,
    pub(crate) to_guest: mpsc::Sender<Frame>,
    pub(crate) reader: PumpTask,
    pub(crate) writer: PumpTask,
}

pub(crate) fn spawn_pumps(link: FrameLink, stats: Arc<Stats>) -> Pumps {
    let (in_tx, from_guest) = mpsc::channel(QUEUE_FRAMES);
    let (to_guest, out_rx) = mpsc::channel(QUEUE_FRAMES);
    let reader = tokio::spawn(read_frames(link.source, in_tx, Arc::clone(&stats)));
    let writer = tokio::spawn(write_frames(link.sink, out_rx, stats));
    Pumps {
        from_guest,
        to_guest,
        reader: PumpTask(reader),
        writer: PumpTask(writer),
    }
}

/// Resolves to the error that ended the pump.
pub(crate) struct PumpTask(JoinHandle<io::Error>);

impl Future for PumpTask {
    type Output = io::Error;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|joined| joined.unwrap_or_else(join_error))
    }
}

impl Drop for PumpTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn join_error(error: JoinError) -> io::Error {
    io::Error::other(error)
}

async fn read_frames(
    mut source: Box<dyn FrameSource>,
    queue: mpsc::Sender<Frame>,
    stats: Arc<Stats>,
) -> io::Error {
    loop {
        let frame = match source.recv().await {
            Ok(frame) => frame,
            Err(error) => return error,
        };
        stats.frames_in.inc();
        // Waiting for room is the backpressure towards the guest.
        if queue.send(frame).await.is_err() {
            return io::Error::other("gateway stopped");
        }
    }
}

async fn write_frames(
    mut sink: Box<dyn FrameSink>,
    mut queue: mpsc::Receiver<Frame>,
    stats: Arc<Stats>,
) -> io::Error {
    let mut retries_seen = 0;
    while let Some(frame) = queue.recv().await {
        if let Err(error) = sink.send(frame).await {
            return error;
        }
        stats.frames_out.inc();
        let retries = sink.retries();
        if retries > retries_seen {
            stats.tx_enobufs_retries.add(retries - retries_seen);
            retries_seen = retries;
        }
    }
    io::Error::other("gateway stopped")
}
