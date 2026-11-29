//! Conflict copies: at most one per transcript and side, so a conflict that keeps being found
//! while a conversation grows cannot fill the disk with copies.

use super::{Directory, HostSessionSync, HostSessionSyncReport, Stamp, files, stamp_file};
use std::fs::{self, File, FileTimes};
use std::io;
use std::time::{Duration, SystemTime};

/// A copy is brought up to date only once its transcript has gone this long without a write,
/// so a conversation in progress is not copied again on every change.
pub(super) const QUIET: Duration = Duration::from_secs(10 * 60);
/// All conflict copies of an account together.
pub(super) const MAX_TOTAL: u64 = 4 * 1024 * 1024 * 1024;
/// Free space a copy must leave on the disk.
pub(super) const MIN_FREE: u64 = 10 * 1024 * 1024 * 1024;

const PREFIX: &str = "conflict-";
const PARTIAL: &str = "partial-";
/// Merge output on its way to the target transcript.
pub(super) const SPOOL: &str = "pending-";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Written,
    Current,
    Deferred,
    OverLimit,
}

impl HostSessionSync {
    /// Keeps the conflicting `source` in `archive`. False while its copy is still out of date
    /// (written to recently, or no room), so an unchanged pair is checked again later.
    pub(super) fn preserve_conflict(
        &mut self,
        source: &File,
        stamp: &Stamp,
        archive: &Directory,
        file_name: &str,
        guest: bool,
        report: &mut HostSessionSyncReport,
    ) -> io::Result<bool> {
        let side = if guest { "vm" } else { "host" };
        let name = format!("{PREFIX}{side}-{file_name}");
        match preserve(source, stamp, archive, &name, self.now())? {
            Outcome::Written => {
                report.conflicts += 1;
                self.over_limit.remove(&name);
                Ok(true)
            }
            Outcome::Current => Ok(true),
            Outcome::Deferred => Ok(false),
            Outcome::OverLimit => {
                if self.over_limit.insert(name) {
                    tracing::warn!(
                        session = file_name,
                        side,
                        "conflicting conversation not copied: copies are at their size limit or the disk is nearly full"
                    );
                }
                Ok(false)
            }
        }
    }

    fn now(&self) -> SystemTime {
        #[cfg(test)]
        return SystemTime::now() + self.clock_skew;
        #[cfg(not(test))]
        SystemTime::now()
    }
}

fn preserve(
    source: &File,
    stamp: &Stamp,
    archive: &Directory,
    name: &str,
    now: SystemTime,
) -> io::Result<Outcome> {
    let existing = match archive.open_file(name, false) {
        Ok(file) => Some(stamp_file(&file)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(existing) = existing {
        if existing.len == stamp.len && existing.modified == stamp.modified {
            return Ok(Outcome::Current);
        }
        let quiet = stamp
            .modified
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= QUIET);
        if !quiet {
            return Ok(Outcome::Deferred);
        }
    }
    let others = other_copies_size(archive, name)?;
    let available = cm_platform::volume_info(&archive.path)?.available_bytes;
    if others.saturating_add(stamp.len) > MAX_TOTAL
        || available < MIN_FREE.saturating_add(stamp.len)
    {
        return Ok(Outcome::OverLimit);
    }
    write(source, stamp, archive, name)?;
    Ok(Outcome::Written)
}

/// Replaces `name` only once the new copy is complete, so a full disk leaves no partial copy.
fn write(source: &File, stamp: &Stamp, archive: &Directory, name: &str) -> io::Result<()> {
    let partial = format!("{PARTIAL}{name}");
    remove_if_present(archive, &partial)?;
    let result = (|| {
        let copy = match archive.clone_file(&partial, source) {
            Ok(copy) => copy,
            Err(_) => {
                remove_if_present(archive, &partial)?;
                let copy = archive.create_file(&partial)?;
                files::copy_append(source, &copy)?;
                copy
            }
        };
        if let Some(modified) = stamp.modified {
            copy.set_times(FileTimes::new().set_modified(modified))?;
        }
        drop(copy);
        archive.rename(&partial, name)
    })();
    if result.is_err() {
        let _ = remove_if_present(archive, &partial);
    }
    result
}

fn other_copies_size(archive: &Directory, except: &str) -> io::Result<u64> {
    let mut total = 0_u64;
    for name in archive.entries()? {
        if name == except || !name.starts_with(PREFIX) {
            continue;
        }
        let metadata = fs::symlink_metadata(archive.path.join(&name))?;
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
        }
    }
    Ok(total)
}

/// Drops what an interrupted synchronization left behind; only its own working files.
pub(super) fn remove_leftovers(archive: &Directory) {
    let Ok(names) = archive.entries() else {
        return;
    };
    for name in names {
        if name.starts_with(PARTIAL) || name.starts_with(SPOOL) {
            let _ = remove_if_present(archive, &name);
        }
    }
}

fn remove_if_present(archive: &Directory, name: &str) -> io::Result<()> {
    match archive.remove(name) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
