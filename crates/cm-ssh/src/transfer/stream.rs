//! Byte streams between a source and a sink: a local file or tar archive (built or
//! unpacked on a blocking thread) and a remote command's output or input.

use std::fs::File;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bytes::{Bytes, BytesMut};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use tokio::sync::mpsc;

use crate::error::Error;
use crate::process::Process;
use crate::transfer::local_io::{CHUNK, ChannelReader, ChannelWriter};
use crate::transfer::safe_fs::{Entry, Tree};
use crate::transfer::tar_in::{Unpacked, unpack};
use crate::transfer::tar_out::write_tar;
use crate::transfer::{Progress, Shell, pipe};

/// Chunks queued between the two ends.
const QUEUE: usize = 32;

pub(crate) enum Source<'a> {
    File(File),
    /// A tar archive of `entries`, gzip-compressed with `gzip`.
    Tar {
        tree: Tree,
        entries: Vec<Entry>,
        gzip: bool,
    },
    Command {
        shell: &'a dyn Shell,
        command: String,
        stdin: Bytes,
    },
}

pub(crate) enum Sink<'a> {
    File(File),
    /// Unpacked into the tree (gunzipped first with `gzip`).
    Tar {
        tree: Tree,
        gzip: bool,
    },
    Command {
        shell: &'a dyn Shell,
        command: String,
        /// Sent on the command's input ahead of the data.
        prefix: Bytes,
    },
}

#[derive(Debug, Default)]
pub(crate) struct Pumped {
    /// Stream bytes (for a tar stream: archive bytes).
    pub(crate) bytes: u64,
    pub(crate) unpacked: Option<Unpacked>,
    /// The sink file, for setting its mode and time afterwards.
    pub(crate) file: Option<File>,
}

/// Moves everything from `source` to `sink`. Plain streams count towards `progress.bytes`
/// here; tar ends count file contents themselves.
pub(crate) async fn pump(
    source: Source<'_>,
    sink: Sink<'_>,
    progress: &Arc<Progress>,
) -> Result<Pumped, Error> {
    let is_plain = matches!(source, Source::File(_)) || matches!(sink, Sink::File(_));
    let (sender, receiver) = mpsc::channel::<Bytes>(QUEUE);
    let (counted_sender, counted_receiver) = mpsc::channel::<Bytes>(QUEUE);
    let produce = produce(source, sender, Arc::clone(progress));
    let relay = async {
        let mut receiver = receiver;
        let mut total = 0u64;
        while let Some(chunk) = receiver.recv().await {
            total += chunk.len() as u64;
            if is_plain {
                progress
                    .bytes
                    .fetch_add(chunk.len() as u64, Ordering::Relaxed);
            }
            if counted_sender.send(chunk).await.is_err() {
                break;
            }
        }
        drop(counted_sender);
        total
    };
    let consume = consume(sink, counted_receiver, Arc::clone(progress));
    let (produced, total, consumed) = tokio::join!(produce, relay, consume);
    // A source that stopped because the sink went away has the less useful error.
    if let Err(error) = produced
        && !matches!(&error, Error::Io(io) if io.kind() == std::io::ErrorKind::BrokenPipe)
    {
        return Err(error);
    }
    let mut pumped = consumed?;
    pumped.bytes = total;
    Ok(pumped)
}

async fn produce(
    source: Source<'_>,
    sender: mpsc::Sender<Bytes>,
    progress: Arc<Progress>,
) -> Result<(), Error> {
    match source {
        Source::File(file) => blocking(move || read_file(file, &sender)).await,
        Source::Tar {
            tree,
            entries,
            gzip,
        } => {
            blocking(move || {
                let mut writer = ChannelWriter::new(sender);
                if gzip {
                    let mut encoder = GzEncoder::new(&mut writer, Compression::fast());
                    write_tar(&tree, &entries, &mut encoder, &progress)?;
                    encoder.finish()?;
                } else {
                    write_tar(&tree, &entries, &mut writer, &progress)?;
                }
                writer.flush()
            })
            .await
        }
        Source::Command {
            shell,
            command,
            stdin,
        } => {
            let Process { input, mut output } = pipe::spawn(shell, &command).await?;
            let send = async {
                if !stdin.is_empty() {
                    input.write(stdin).await?;
                }
                input.eof().await
            };
            let (sent, finished) = tokio::join!(send, pipe::finish(&mut output, Some(&sender), 0));
            finished?;
            if let Err(error) = sent {
                tracing::debug!(%error, "command input not fully sent");
            }
            Ok(())
        }
    }
}

async fn consume(
    sink: Sink<'_>,
    receiver: mpsc::Receiver<Bytes>,
    progress: Arc<Progress>,
) -> Result<Pumped, Error> {
    match sink {
        Sink::File(file) => {
            let file = blocking_value(move || write_file(file, receiver)).await?;
            Ok(Pumped {
                file: Some(file),
                ..Pumped::default()
            })
        }
        Sink::Tar { tree, gzip } => {
            let unpacked = tokio::task::spawn_blocking(move || {
                let mut reader = ChannelReader::new(receiver);
                let result = if gzip {
                    unpack(&tree, GzDecoder::new(&mut reader), &progress)
                } else {
                    unpack(&tree, &mut reader, &progress)
                };
                // Drain so the source sees the end rather than a broken pipe.
                let _ = std::io::copy(&mut reader, &mut std::io::sink());
                result
            })
            .await
            .map_err(join_error)??;
            Ok(Pumped {
                unpacked: Some(unpacked),
                ..Pumped::default()
            })
        }
        Sink::Command {
            shell,
            command,
            prefix,
        } => {
            let Process { input, mut output } = pipe::spawn(shell, &command).await?;
            let (fed, finished) = tokio::join!(
                pipe::feed(&input, prefix, receiver),
                pipe::finish(&mut output, None, 64 * 1024)
            );
            finished?;
            fed?;
            Ok(Pumped::default())
        }
    }
}

fn read_file(mut file: File, sender: &mpsc::Sender<Bytes>) -> std::io::Result<()> {
    loop {
        let mut buffer = BytesMut::zeroed(CHUNK);
        let mut filled = 0;
        while filled < CHUNK {
            let read = file.read(&mut buffer[filled..])?;
            if read == 0 {
                break;
            }
            filled += read;
        }
        if filled == 0 {
            return Ok(());
        }
        buffer.truncate(filled);
        if sender.blocking_send(buffer.freeze()).is_err() {
            return Ok(());
        }
    }
}

fn write_file(mut file: File, mut receiver: mpsc::Receiver<Bytes>) -> std::io::Result<File> {
    while let Some(chunk) = receiver.blocking_recv() {
        file.write_all(&chunk)?;
    }
    Ok(file)
}

async fn blocking(
    work: impl FnOnce() -> std::io::Result<()> + Send + 'static,
) -> Result<(), Error> {
    blocking_value(work).await
}

pub(crate) async fn blocking_value<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(join_error)?
        .map_err(Error::Io)
}

pub(crate) fn join_error(error: tokio::task::JoinError) -> Error {
    Error::Io(std::io::Error::other(format!(
        "a worker thread failed: {error}"
    )))
}
