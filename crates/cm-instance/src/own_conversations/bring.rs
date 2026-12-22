//! Bringing one file of the account's own up to date in the library: what is missing is copied,
//! an unfinished copy is completed, a record that was cut in two is joined, and what says
//! something else stays as it is on both sides. Blocking.

use std::fs::File;
use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use cm_conversations::is_protected;

use super::folder::{Folder, copy};
use super::record::{Rest, Use, ends_alike, join, last_line_end, shared_length};

/// How a file went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The library had none.
    New,
    /// The library had the beginning of it.
    Completed,
    Joined,
    Present,
    /// The library has another version, which stays.
    Diverged,
    /// Empty, or gone meanwhile.
    Skipped,
}

/// Brings the file `name` of `own` into `library`, the folders of the same path; `library` is
/// asked for only when there is something to bring.
pub(super) fn bring(
    own: &Folder,
    name: &str,
    by: Use,
    library: impl FnOnce() -> io::Result<Folder>,
) -> io::Result<Outcome> {
    let Some(source) = own.file(name)? else {
        return Ok(Outcome::Skipped);
    };
    let is_record = is_protected(name);
    let found = source.metadata()?;
    let changed = found.modified()?;
    let end = if by.is_written && is_record {
        last_line_end(&source, found.len())?
    } else {
        found.len()
    };
    if end == 0 {
        return Ok(Outcome::Skipped);
    }
    let library = library()?;
    let there = match library.file(name)? {
        Some(there) => there,
        None if library.publish(name, &source, end, changed)? => return Ok(Outcome::New),
        // Somebody else was faster.
        None => library
            .file(name)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?,
    };
    let existing = there.metadata()?;
    let (size, was) = (existing.len(), existing.modified()?);
    if size == end && seconds(was) == seconds(changed) && ends_alike(&source, &there, size)? {
        return Ok(Outcome::Present);
    }
    let shared = shared_length(&source, &there, end.min(size))?;
    if shared == end {
        return Ok(Outcome::Present);
    }
    // Somebody may be writing to the library's by now, which `join` takes care of.
    if shared == size && !(by.is_open && is_record) {
        let target = library.end_of(name)?;
        copy(&source, &target, shared, end)?;
        date(&target, changed.max(was));
        target.sync_all()?;
        return Ok(Outcome::Completed);
    }
    if !is_record {
        return Ok(Outcome::Diverged);
    }
    let start = last_line_end(&there, shared)?;
    let ours = Rest::read(&source, start, end)?;
    let mut theirs = Rest::read_complete(&there, start, size)?;
    if !join(&ours, &mut theirs, by, || library.end_of(name))? {
        return Ok(Outcome::Diverged);
    }
    if there.metadata()?.len() == size {
        return Ok(Outcome::Present);
    }
    if let Ok(target) = library.end_of(name) {
        date(&target, changed.max(was));
    }
    Ok(Outcome::Joined)
}

/// The conversation's time, not that of its copying, as well as it goes: lists go by it.
fn date(target: &File, time: SystemTime) {
    if let Err(error) = target.set_modified(time) {
        tracing::debug!(%error, "a conversation keeps the time it was copied at");
    }
}

fn seconds(time: SystemTime) -> i64 {
    let since = |time: Result<std::time::Duration, std::time::SystemTimeError>| match time {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    };
    since(time.duration_since(UNIX_EPOCH))
}
