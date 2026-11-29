//! One file over SFTP: pipelined, and from `SPLIT_AT` up cut into blocks that several
//! sessions (on several connections) move at once. Written under a temporary name, then
//! given its mode and time and renamed into place.

use std::fs::File;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use tokio::sync::mpsc;

use crate::connection::Connection;
use crate::error::Error;
use crate::sftp::bulk::{self, Blocks};
use crate::sftp::{FileAttributes, RemoteFile, Sftp, codec};
use crate::transfer::local_io::{read_exact_at, temp_name, write_all_at};
use crate::transfer::machine::CHANNELS_PER_CONNECTION;
use crate::transfer::stream::join_error;
use crate::transfer::{Progress, remote_path};

/// Files at least this big are split across sessions.
pub(crate) const SPLIT_AT: u64 = 64 * 1024 * 1024;
/// Block size sessions take from the shared queue.
const BLOCK: u64 = 8 * 1024 * 1024;
/// SFTP sessions per connection for a split file: each channel has its own window
/// (OpenSSH gives 2 MiB, we give 16 MiB), so more channels fill a long link. Measured at
/// 80 ms RTT: 1 → 86/301 MB/s, 2 → 157/479, 4 → 275/718 (up/down, 4 connections).
const SESSIONS_PER_CONNECTION: usize = 4;

/// Removes a remote temporary file when dropped, unless disarmed.
pub(crate) struct RemoteCleanup {
    sftp: Option<Sftp>,
    path: String,
}

impl RemoteCleanup {
    pub(crate) fn new(sftp: &Sftp, path: &str) -> Self {
        Self {
            sftp: Some(sftp.clone()),
            path: path.to_owned(),
        }
    }

    pub(crate) fn disarm(&mut self) {
        self.sftp = None;
    }
}

impl Drop for RemoteCleanup {
    fn drop(&mut self) {
        let Some(sftp) = self.sftp.take() else {
            return;
        };
        let path = std::mem::take(&mut self.path);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = sftp.remove(&path).await;
            });
        }
    }
}

/// SFTP sessions for one file: one, or for a big file up to `parallel` spread over the
/// connections.
pub(crate) async fn sessions(
    first: Sftp,
    connections: &[Connection],
    size: u64,
    parallel: usize,
) -> Result<Vec<Sftp>, Error> {
    let wanted = if size >= SPLIT_AT {
        (parallel.max(1) * SESSIONS_PER_CONNECTION).min(connections.len() * SESSIONS_PER_CONNECTION)
    } else {
        1
    };
    // The first connection already has `first`; no connection goes past its channel budget
    // (one more for its spare channel).
    let mut free: Vec<usize> = connections
        .iter()
        .map(|connection| CHANNELS_PER_CONNECTION.saturating_sub(connection.open_channels() + 1))
        .collect();
    let mut chosen = Vec::new();
    for (index, connection) in connections.iter().enumerate().cycle().skip(1) {
        if chosen.len() + 1 >= wanted || free.iter().all(|&slots| slots == 0) {
            break;
        }
        if free[index] > 0 {
            free[index] -= 1;
            chosen.push(connection);
        }
    }
    let opening = chosen.into_iter().map(Connection::sftp);
    let mut sessions = vec![first];
    let mut first_error = None;
    for result in futures::future::join_all(opening).await {
        match result {
            Ok(session) => sessions.push(session),
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    if let Some(error) = first_error {
        tracing::debug!(%error, "an extra SFTP session failed; continuing with fewer");
    }
    Ok(sessions)
}

pub(crate) struct LocalFile {
    pub(crate) file: File,
    pub(crate) size: u64,
    pub(crate) mode: u32,
    pub(crate) mtime: i64,
}

/// Uploads `source` to `target` (an SFTP path) through `sessions`.
pub(crate) async fn upload(
    source: LocalFile,
    sessions: &[Sftp],
    target: &str,
    progress: &Arc<Progress>,
) -> Result<(), Error> {
    let Some(first) = sessions.first() else {
        return Err(Error::Closed);
    };
    let (parent, name) = remote_path::split(target);
    let temp = remote_path::join(parent, &temp_name(name));
    let mut cleanup = RemoteCleanup::new(first, &temp);
    let create = FileAttributes {
        permissions: Some(0o600),
        ..FileAttributes::default()
    };
    // A fresh, unique name needs no truncation, so every session can open it at once.
    let flags = codec::OPEN_WRITE | codec::OPEN_CREATE;
    let files: Vec<RemoteFile> =
        futures::future::try_join_all(sessions.iter().map(|sftp| sftp.open(&temp, flags, &create)))
            .await?;
    let blocks = Blocks::new(source.size, BLOCK);
    let file = Arc::new(source.file);
    let mut readers = Vec::new();
    let mut runs = Vec::new();
    for (sftp, handle) in sessions.iter().zip(&files) {
        let chunk = bulk::write_chunk(sftp).await;
        let header = codec::write_header_len(&handle.handle);
        let (sender, receiver) = mpsc::channel(bulk::DEPTH);
        let (file, blocks) = (Arc::clone(&file), Arc::clone(&blocks));
        readers.push(tokio::task::spawn_blocking(move || {
            read_blocks(&file, &blocks, chunk, header, &sender)
        }));
        runs.push(async move {
            let mut receiver = receiver;
            bulk::upload(sftp, handle, &mut receiver, progress).await
        });
    }
    let results = futures::future::join_all(runs).await;
    for reader in readers {
        reader.await.map_err(join_error)??;
    }
    results.into_iter().collect::<Result<Vec<()>, Error>>()?;
    futures::future::try_join_all(
        sessions
            .iter()
            .zip(&files)
            .map(|(sftp, file)| sftp.close(file)),
    )
    .await?;
    let attributes = FileAttributes {
        permissions: Some(source.mode & 0o7777),
        atime: Some(clamp_time(source.mtime)),
        mtime: Some(clamp_time(source.mtime)),
        ..FileAttributes::default()
    };
    // Mode, time and rename go out together: one round trip.
    let set = first.setstat_pending(&temp, &attributes)?;
    let rename = first.rename_pending(&temp, target)?;
    let (set, renamed) = tokio::join!(set, rename);
    renamed?;
    if let Err(error) = set {
        tracing::debug!(%error, "could not set the uploaded file's mode and time");
    }
    cleanup.disarm();
    Ok(())
}

fn read_blocks(
    file: &File,
    blocks: &Blocks,
    chunk: usize,
    header: usize,
    chunks: &mpsc::Sender<(u64, BytesMut)>,
) -> std::io::Result<()> {
    while let Some((start, end)) = blocks.take() {
        let mut offset = start;
        while offset < end {
            let length = ((end - offset) as usize).min(chunk);
            let mut packet = BytesMut::zeroed(header + length);
            read_exact_at(file, &mut packet[header..], offset)?;
            if chunks.blocking_send((offset, packet)).is_err() {
                return Ok(());
            }
            offset += length as u64;
        }
    }
    Ok(())
}

/// Downloads `source` (an SFTP path of `size` bytes) into the open local `file`.
pub(crate) async fn download(
    sessions: &[Sftp],
    source: &str,
    size: u64,
    file: File,
    progress: &Arc<Progress>,
) -> Result<File, Error> {
    let attributes = FileAttributes::default();
    let files: Vec<RemoteFile> = futures::future::try_join_all(
        sessions
            .iter()
            .map(|sftp| sftp.open(source, codec::OPEN_READ, &attributes)),
    )
    .await?;
    let blocks = Blocks::new(size, BLOCK);
    let (sender, mut receiver) = mpsc::channel::<(u64, Bytes)>(bulk::DEPTH * sessions.len());
    let file = Arc::new(file);
    let writer_file = Arc::clone(&file);
    let writer = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        while let Some((offset, data)) = receiver.blocking_recv() {
            write_all_at(&writer_file, &data, offset)?;
        }
        Ok(())
    });
    let runs = sessions
        .iter()
        .zip(&files)
        .map(|(sftp, handle)| bulk::download(sftp, handle, &blocks, &sender, progress));
    let results = futures::future::join_all(runs).await;
    drop(sender);
    let written = writer.await.map_err(join_error)?;
    let closed = futures::future::join_all(
        sessions
            .iter()
            .zip(&files)
            .map(|(sftp, file)| sftp.close(file)),
    )
    .await;
    written?;
    results.into_iter().collect::<Result<Vec<()>, Error>>()?;
    if let Some(Err(error)) = closed.into_iter().find(Result::is_err) {
        tracing::debug!(%error, "could not close a remote file");
    }
    Arc::try_unwrap(file).map_err(|_| Error::Io(std::io::Error::other("the file is still in use")))
}

pub(crate) fn clamp_time(seconds: i64) -> u32 {
    u32::try_from(seconds.max(0)).unwrap_or(u32::MAX)
}
