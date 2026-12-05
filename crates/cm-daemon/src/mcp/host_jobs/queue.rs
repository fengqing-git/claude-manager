//! The shared build slots, read from the files cm-hostctl keeps there (its `build_slots`).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use super::types::BUILD_SLOTS;

const LOCK_TRIES: u32 = 50;
const LOCK_PAUSE: Duration = Duration::from_millis(10);
/// A waiter not heard from for this long has lost its place.
const STALE_AFTER: Duration = Duration::from_secs(15);
const MAX_NOTE: u64 = 8 * 1024;
const MAX_TICKETS: usize = 256;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Note {
    pub(super) account: String,
    pub(super) connection: Option<String>,
    pub(super) command: String,
    /// Unix milliseconds.
    pub(super) since: u64,
}

/// The notes of the running builds and of the waiting ones, first in line first.
pub(super) fn read(folder: &Path) -> io::Result<(Vec<Note>, Vec<Note>)> {
    let mut running = Vec::new();
    let mut queued = Vec::new();
    if !folder.is_dir() {
        return Ok((running, queued));
    }
    // Keeps builds from taking turns while they are looked at; best effort.
    let _line = lock_line(folder);
    for number in 1..=BUILD_SLOTS {
        if is_held(&folder.join(format!("slot-{number}.lock")))? {
            running.push(note(&folder.join(format!("slot-{number}.json"))));
        }
    }
    let mut tickets: Vec<u64> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?
                .strip_prefix("ticket-")?
                .strip_suffix(".lock")?
                .parse()
                .ok()
        })
        .take(MAX_TICKETS)
        .collect();
    tickets.sort_unstable();
    for number in tickets {
        let lock = folder.join(format!("ticket-{number}.lock"));
        if is_held(&lock)? && !is_stale(&lock) {
            queued.push(note(&folder.join(format!("ticket-{number}.json"))));
        }
    }
    Ok((running, queued))
}

fn lock_line(folder: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(folder.join("queue.lock"))
        .ok()?;
    for _ in 0..LOCK_TRIES {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_PAUSE),
            Err(TryLockError::Error(_)) => return None,
        }
    }
    None
}

/// Whether someone holds the lock; a lock taken to find out is let go at once.
fn is_held(path: &Path) -> io::Result<bool> {
    let file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn is_stale(lock: &Path) -> bool {
    fs::metadata(lock)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age > STALE_AFTER)
}

fn note(path: &Path) -> Note {
    let mut bytes = Vec::new();
    let is_read = cm_platform::open_without_links(path)
        .and_then(|file| file.take(MAX_NOTE).read_to_end(&mut bytes))
        .is_ok();
    if is_read {
        serde_json::from_slice(&bytes).unwrap_or_default()
    } else {
        Note::default()
    }
}
