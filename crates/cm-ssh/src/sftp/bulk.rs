//! Pipelined bulk transfer of one file over one or more SFTP sessions. The file is cut
//! into blocks that sessions take from a shared queue (so a slow session never holds the
//! others up); within a block each session keeps `depth` requests in flight.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::{Bytes, BytesMut};
use tokio::sync::mpsc;

use crate::error::Error;
use crate::sftp::codec;
use crate::sftp::session::Pending;
use crate::sftp::{RemoteFile, Sftp, expect_ok, read_reply};
use crate::transfer::Progress;

/// Requests kept in flight per session.
pub(crate) const DEPTH: usize = 64;
/// Largest READ or WRITE we send, whatever the server allows.
pub(crate) const MAX_REQUEST: u32 = 256 * 1024;

/// The blocks of a file still to transfer.
#[derive(Debug)]
pub(crate) struct Blocks {
    next: AtomicU64,
    end: u64,
    block: u64,
}

impl Blocks {
    pub(crate) fn new(size: u64, block: u64) -> Arc<Self> {
        Arc::new(Self {
            next: AtomicU64::new(0),
            end: size,
            block: block.max(1),
        })
    }

    /// The next `[start, end)` range, if any is left.
    pub(crate) fn take(&self) -> Option<(u64, u64)> {
        let start = self.next.fetch_add(self.block, Ordering::AcqRel);
        (start < self.end).then(|| (start, (start + self.block).min(self.end)))
    }
}

/// Reads blocks of `file` and hands each chunk to `sink` with its offset.
pub(crate) async fn download(
    sftp: &Sftp,
    file: &RemoteFile,
    blocks: &Blocks,
    sink: &mpsc::Sender<(u64, Bytes)>,
    progress: &Progress,
) -> Result<(), Error> {
    let chunk = sftp.limits().await.read.min(MAX_REQUEST);
    let mut current: Option<(u64, u64)> = None;
    let mut short: VecDeque<(u64, u32)> = VecDeque::new();
    let mut inflight: VecDeque<(u64, u32, Pending)> = VecDeque::new();
    loop {
        while inflight.len() < DEPTH {
            let next = short
                .pop_front()
                .or_else(|| next_chunk(&mut current, blocks, chunk));
            let Some((offset, length)) = next else { break };
            inflight.push_back((offset, length, sftp.read_pending(file, offset, length)?));
        }
        let Some((offset, length, pending)) = inflight.pop_front() else {
            return Ok(());
        };
        let Some(data) = read_reply(pending.await?, length)? else {
            return Err(Error::remote(
                "the remote file got shorter while it was read",
            ));
        };
        let received = data.len() as u32;
        if received == 0 {
            return Err(Error::invalid_data(
                "the SFTP server returned an empty read",
            ));
        }
        progress
            .bytes
            .fetch_add(u64::from(received), Ordering::Relaxed);
        if sink.send((offset, data)).await.is_err() {
            return Err(Error::Io(std::io::Error::other("the local writer stopped")));
        }
        if received < length {
            short.push_back((offset + u64::from(received), length - received));
        }
    }
}

fn next_chunk(current: &mut Option<(u64, u64)>, blocks: &Blocks, chunk: u32) -> Option<(u64, u32)> {
    loop {
        if let Some((start, end)) = current
            && *start < *end
        {
            let length = (*end - *start).min(u64::from(chunk)) as u32;
            let offset = *start;
            *start += u64::from(length);
            return Some((offset, length));
        }
        *current = Some(blocks.take()?);
    }
}

/// Writes the chunks from `chunks` (payloads behind [`codec::write_header_len`] reserved
/// bytes) into `file`, keeping up to `DEPTH` writes unacknowledged.
pub(crate) async fn upload(
    sftp: &Sftp,
    file: &RemoteFile,
    chunks: &mut mpsc::Receiver<(u64, BytesMut)>,
    progress: &Progress,
) -> Result<(), Error> {
    let header = codec::write_header_len(&file.handle);
    let mut inflight: VecDeque<(u64, Pending)> = VecDeque::new();
    loop {
        if inflight.len() < DEPTH {
            match chunks.recv().await {
                Some((offset, packet)) => {
                    let length = (packet.len() - header) as u64;
                    inflight.push_back((length, sftp.write_prepared(file, offset, packet)?));
                    continue;
                }
                None if inflight.is_empty() => return Ok(()),
                None => {}
            }
        }
        if let Some((length, pending)) = inflight.pop_front() {
            expect_ok(pending.await?, "the remote file")?;
            progress.bytes.fetch_add(length, Ordering::Relaxed);
        }
    }
}

/// The WRITE chunk size for this session.
pub(crate) async fn write_chunk(sftp: &Sftp) -> usize {
    sftp.limits().await.write.min(MAX_REQUEST) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cover_the_file_exactly_once() {
        let blocks = Blocks::new(10, 4);
        assert_eq!(blocks.take(), Some((0, 4)));
        assert_eq!(blocks.take(), Some((4, 8)));
        assert_eq!(blocks.take(), Some((8, 10)));
        assert_eq!(blocks.take(), None);
        assert_eq!(blocks.take(), None);
    }

    #[test]
    fn chunks_walk_blocks_in_order() {
        let blocks = Blocks::new(10, 6);
        let mut current = None;
        let mut chunks = Vec::new();
        while let Some(chunk) = next_chunk(&mut current, &blocks, 4) {
            chunks.push(chunk);
        }
        assert_eq!(chunks, [(0, 4), (4, 2), (6, 4)]);
    }
}
