//! Reading ahead on a helper thread, so the disk, the hash and the cipher work at once.
//!
//! Buffers circulate between the two sides, so memory stays at a few blocks however large the
//! file. Plaintext buffers are zeroed when dropped.

use std::io::{self, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use zeroize::Zeroizing;

use super::error::{ArchiveError, Result, Role};
use super::format::BLOCK;

/// Blocks in flight between the two sides.
const DEPTH: usize = 4;
/// Ciphertext is handed to the writing thread in pieces this large.
const WRITE_CHUNK: usize = 1 << 20;

pub(super) type Buffer = Zeroizing<Vec<u8>>;

/// One block read by the helper: `length` bytes of `buffer`, from `offset` in its file.
pub(super) struct Block {
    pub buffer: Buffer,
    pub offset: u64,
    pub length: usize,
}

enum Message {
    Block(Block),
    End,
}

/// The reading side: takes empty buffers and sends them back filled.
pub(super) struct Feeder {
    full: SyncSender<Message>,
    free: Receiver<Buffer>,
}

impl Feeder {
    /// An empty buffer of one block, or `None` when the consumer stopped.
    pub(super) fn buffer(&mut self) -> Option<Buffer> {
        self.free.recv().ok()
    }

    /// Hands a block over; `false` when the consumer stopped.
    pub(super) fn send(&mut self, block: Block) -> bool {
        self.full.send(Message::Block(block)).is_ok()
    }
}

/// The consuming side: receives filled buffers in order and returns them for reuse.
pub(super) struct Drain {
    full: Receiver<Message>,
    free: SyncSender<Buffer>,
    reader_failed: bool,
}

impl Drain {
    /// The next block, `Ok(None)` at the end, or an error when the reader gave up; that error
    /// is replaced by the reader's own.
    pub(super) fn next(&mut self) -> Result<Option<Block>> {
        match self.full.recv() {
            Ok(Message::Block(block)) => Ok(Some(block)),
            Ok(Message::End) => Ok(None),
            Err(_) => {
                self.reader_failed = true;
                Err(ArchiveError::Cancelled)
            }
        }
    }

    pub(super) fn recycle(&mut self, buffer: Buffer) {
        let _ = self.free.send(buffer);
    }
}

/// The reader stopped because the consumer did; its result says nothing more.
fn stopped() -> ArchiveError {
    ArchiveError::Invalid("archive reader stopped")
}

/// Runs `read` on a helper thread while `consume` takes what it reads, in order.
pub(super) fn read_ahead<T>(
    read: impl FnOnce(&mut Feeder) -> Result<()> + Send,
    consume: impl FnOnce(&mut Drain) -> Result<T>,
) -> Result<T> {
    let (full_sender, full) = sync_channel(DEPTH);
    let (free, free_receiver) = sync_channel(DEPTH + 2);
    for _ in 0..DEPTH + 2 {
        let _ = free.send(Zeroizing::new(vec![0; BLOCK]));
    }
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut feeder = Feeder {
                full: full_sender,
                free: free_receiver,
            };
            let result = read(&mut feeder);
            if result.is_ok() && feeder.full.send(Message::End).is_err() {
                return Err(stopped());
            }
            result
        });
        let mut drain = Drain {
            full,
            free,
            reader_failed: false,
        };
        let consumed = consume(&mut drain);
        let reader_failed = drain.reader_failed;
        // Dropping the drain releases a reader waiting for room or for a buffer.
        drop(drain);
        let read = reader
            .join()
            .unwrap_or_else(|_| Err(ArchiveError::Invalid("archive reader panicked")));
        match (consumed, read) {
            (Ok(value), Ok(())) => Ok(value),
            (Err(_), Err(error)) if reader_failed => Err(error),
            (Ok(_), Err(error)) => Err(error),
            (Err(error), _) => Err(error),
        }
    })
}

/// Writes the copy on a helper thread with what `produce` writes into the [`Write`] it is
/// given; a failure to write is the destination's.
pub(super) fn write_behind<T>(
    output: &mut (impl Write + Send),
    produce: impl FnOnce(&mut ChunkWriter) -> Result<T>,
) -> Result<T> {
    let (sender, receiver) = sync_channel::<Vec<u8>>(DEPTH * 2);
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> io::Result<()> {
            for chunk in receiver {
                output.write_all(&chunk)?;
            }
            output.flush()
        });
        let mut chunks = ChunkWriter {
            sender: Some(sender),
            pending: Vec::with_capacity(WRITE_CHUNK),
        };
        let produced = produce(&mut chunks).and_then(|value| {
            chunks.flush().map_err(ArchiveError::Io)?;
            Ok(value)
        });
        drop(chunks);
        let written = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("archive writer panicked")));
        match (produced, written) {
            (Ok(value), Ok(())) => Ok(value),
            // The producer only saw the writer go away; the writer knows why.
            (_, Err(source)) => Err(ArchiveError::File {
                role: Role::Destination,
                source,
            }),
            (Err(error), Ok(())) => Err(error),
        }
    })
}

/// Collects bytes into large pieces for the writing thread.
pub(super) struct ChunkWriter {
    sender: Option<SyncSender<Vec<u8>>>,
    pending: Vec<u8>,
}

impl ChunkWriter {
    fn send_pending(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::replace(&mut self.pending, Vec::with_capacity(WRITE_CHUNK));
        self.sender
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?
            .send(chunk)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the archive writer stopped"))
    }
}

impl Write for ChunkWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let room = WRITE_CHUNK - self.pending.len();
        let taken = bytes.len().min(room);
        self.pending.extend_from_slice(&bytes[..taken]);
        if self.pending.len() >= WRITE_CHUNK {
            self.send_pending()?;
        }
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send_pending()
    }
}

/// Whether every byte is zero, at the speed of memory rather than one byte at a time.
pub(super) fn is_zero(bytes: &[u8]) -> bool {
    let (chunks, rest) = bytes.as_chunks::<4096>();
    chunks
        .iter()
        .all(|chunk| chunk.iter().fold(0, |any, byte| any | byte) == 0)
        && rest.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_detection_finds_a_single_byte_anywhere() {
        let mut block = vec![0_u8; BLOCK + 17];
        assert!(is_zero(&block));
        for at in [0, 4095, 4096, BLOCK - 1, BLOCK + 16] {
            block[at] = 1;
            assert!(!is_zero(&block), "{at}");
            block[at] = 0;
        }
        assert!(is_zero(&[]));
    }

    #[test]
    fn the_consumer_sees_every_block_in_order() {
        let total = read_ahead(
            |feeder| {
                for index in 0..64_u64 {
                    let Some(mut buffer) = feeder.buffer() else {
                        return Err(stopped());
                    };
                    buffer[0] = index as u8;
                    if !feeder.send(Block {
                        buffer,
                        offset: index,
                        length: 1,
                    }) {
                        return Err(stopped());
                    }
                }
                Ok(())
            },
            |drain| {
                let mut expected = 0;
                while let Some(Block { buffer, offset, .. }) = drain.next()? {
                    assert_eq!(offset, expected);
                    assert_eq!(buffer[0], expected as u8);
                    drain.recycle(buffer);
                    expected += 1;
                }
                Ok(expected)
            },
        )
        .unwrap();
        assert_eq!(total, 64);
    }

    #[test]
    fn a_reader_failure_wins_over_what_the_consumer_saw() {
        let result = read_ahead(
            |_| Err(ArchiveError::SourceChanged("gone")),
            |drain| drain.next().map(|_| ()),
        );
        assert!(matches!(result, Err(ArchiveError::SourceChanged("gone"))));
    }

    #[test]
    fn a_consumer_failure_stops_the_reader() {
        let result: Result<()> = read_ahead(
            |feeder| {
                while let Some(buffer) = feeder.buffer() {
                    if !feeder.send(Block {
                        buffer,
                        offset: 0,
                        length: 0,
                    }) {
                        return Err(stopped());
                    }
                }
                Err(stopped())
            },
            |drain| {
                drain.next()?;
                Err(ArchiveError::Invalid("consumer"))
            },
        );
        assert!(matches!(result, Err(ArchiveError::Invalid("consumer"))));
    }

    #[test]
    fn written_bytes_arrive_whole_and_a_writer_failure_is_reported() {
        let mut output = Vec::new();
        let data: Vec<u8> = (0..3 * WRITE_CHUNK + 5).map(|i| i as u8).collect();
        write_behind(&mut output, |writer| {
            for piece in data.chunks(70_001) {
                writer.write_all(piece).map_err(ArchiveError::Io)?;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(output, data);

        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let result = write_behind(&mut Full, |writer| {
            for _ in 0..64 {
                writer
                    .write_all(&[1; WRITE_CHUNK])
                    .map_err(ArchiveError::Io)?;
            }
            Ok(())
        });
        assert!(matches!(
            result,
            Err(ArchiveError::File { role: Role::Destination, source })
                if source.kind() == io::ErrorKind::StorageFull
        ));
    }
}
