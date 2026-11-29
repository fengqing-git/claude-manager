//! Folders over SFTP alone, for servers without tar (or without a POSIX shell): folders are
//! created first, then many files move at once over the sessions, each written under a
//! temporary name and renamed into place.

use std::path::Path;
use std::sync::{Arc, Mutex};

use futures::stream::{FuturesUnordered, StreamExt};

use crate::error::Error;
use crate::sftp::Sftp;
use crate::transfer::Progress;
use crate::transfer::download::set_mode;
use crate::transfer::file::{self, LocalFile};
use crate::transfer::local_io::temp_name;
use crate::transfer::remote_path::join;
use crate::transfer::safe_fs::{Entry, Kind, Tree};
use crate::transfer::stream::blocking_value;

/// Files in flight at once, spread over the sessions.
const FILES_IN_FLIGHT: usize = 16;

/// Copies the local folder `source` (its `entries`) to `target` on the server.
pub(crate) async fn upload(
    source: &Path,
    entries: &[Entry],
    sessions: &[Sftp],
    target: &str,
    progress: &Arc<Progress>,
) -> Result<(), Error> {
    let Some(first) = sessions.first() else {
        return Err(Error::Closed);
    };
    if first.stat_if_exists(target).await?.is_none() {
        first.mkdir(target, Some(0o755)).await?;
    }
    // Level by level, so every parent exists before its children.
    let mut folders: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.kind == Kind::Dir)
        .collect();
    folders.sort_by_key(|entry| entry.path.matches('/').count());
    for depth in folders.chunk_by(|a, b| a.path.matches('/').count() == b.path.matches('/').count())
    {
        let made = depth.iter().map(|entry| async move {
            let path = join(target, &entry.path);
            match first.mkdir(&path, Some(entry.mode & 0o7777)).await {
                Ok(()) => Ok(()),
                // Already there (a merge): fine if it is a folder.
                Err(error) => match first.stat_if_exists(&path).await? {
                    Some(attributes) if attributes.is_dir() => Ok(()),
                    _ => Err(error),
                },
            }
        });
        futures::future::try_join_all(made).await?;
    }
    let root = source.to_path_buf();
    let tree = Arc::new(Mutex::new(blocking_value(move || Tree::open(&root)).await?));
    let files: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.kind == Kind::File)
        .collect();
    let mut running = FuturesUnordered::new();
    for (index, entry) in files.into_iter().enumerate() {
        if running.len() >= FILES_IN_FLIGHT
            && let Some(result) = running.next().await
        {
            result?;
        }
        let session = &sessions[index % sessions.len()];
        let tree = Arc::clone(&tree);
        running.push(async move {
            let path = entry.path.clone();
            let file =
                blocking_value(move || tree.lock().map_err(poisoned)?.open_read(&path)).await?;
            let local = LocalFile {
                file,
                size: entry.size,
                mode: entry.mode,
                mtime: entry.mtime,
            };
            file::upload(
                local,
                std::slice::from_ref(session),
                &join(target, &entry.path),
                progress,
            )
            .await?;
            progress
                .files
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok::<(), Error>(())
        });
    }
    while let Some(result) = running.next().await {
        result?;
    }
    Ok(())
}

/// Copies `entries` under `source` on the server into the local `tree` (its root is the
/// destination folder).
pub(crate) async fn download(
    sessions: &[Sftp],
    source: &str,
    entries: &[Entry],
    tree: Tree,
    progress: &Arc<Progress>,
) -> Result<(), Error> {
    let folders: Vec<String> = entries
        .iter()
        .filter(|entry| entry.kind == Kind::Dir)
        .map(|entry| entry.path.clone())
        .collect();
    let tree = blocking_value(move || {
        for folder in &folders {
            tree.create_dirs(folder)?;
        }
        Ok(tree)
    })
    .await?;
    let tree = Arc::new(Mutex::new(tree));
    let files: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.kind == Kind::File)
        .collect();
    let mut running = FuturesUnordered::new();
    for (index, entry) in files.into_iter().enumerate() {
        if running.len() >= FILES_IN_FLIGHT
            && let Some(result) = running.next().await
        {
            result?;
        }
        let session = &sessions[index % sessions.len()];
        let tree = Arc::clone(&tree);
        running.push(async move {
            download_one(session, &join(source, &entry.path), entry, tree, progress).await
        });
    }
    while let Some(result) = running.next().await {
        result?;
    }
    Ok(())
}

async fn download_one(
    session: &Sftp,
    remote: &str,
    entry: &Entry,
    tree: Arc<Mutex<Tree>>,
    progress: &Arc<Progress>,
) -> Result<(), Error> {
    let temp = match entry.path.rsplit_once('/') {
        Some((parent, name)) => format!("{parent}/{}", temp_name(name)),
        None => temp_name(&entry.path),
    };
    let (opened_tree, opened_temp) = (Arc::clone(&tree), temp.clone());
    let file = blocking_value(move || {
        opened_tree
            .lock()
            .map_err(poisoned)?
            .create_new(&opened_temp, 0o600)
    })
    .await?;
    let downloaded = file::download(
        std::slice::from_ref(session),
        remote,
        entry.size,
        file,
        progress,
    )
    .await;
    let (path, mode, mtime) = (entry.path.clone(), entry.mode, entry.mtime);
    let file = match downloaded {
        Ok(file) => file,
        Err(error) => {
            let _ = blocking_value(move || tree.lock().map_err(poisoned)?.remove_file(&temp)).await;
            return Err(error);
        }
    };
    blocking_value(move || {
        let tree = tree.lock().map_err(poisoned)?;
        let finished = (|| {
            set_mode(&file, mode)?;
            let time = std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(u64::try_from(mtime).unwrap_or(0));
            file.set_times(std::fs::FileTimes::new().set_modified(time))?;
            drop(file);
            tree.rename(&temp, &path)
        })();
        if finished.is_err() {
            let _ = tree.remove_file(&temp);
        }
        finished
    })
    .await?;
    progress
        .files
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn poisoned<T>(_: std::sync::PoisonError<T>) -> std::io::Error {
    std::io::Error::other("a transfer worker failed")
}
