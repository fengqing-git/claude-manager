//! The files of an account's disk folder: what there is, copying them, comparing the copies,
//! and deleting a folder nothing needs. Everything here blocks.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use cm_vm::disk::{self, Contents, Step};

use super::{gate, marker};

/// Without them Linux does not start from a folder.
pub(super) const NEEDED: [&str; 2] = ["disk.img", "seed.img"];
/// The lock of the Linux that runs, and what a Mac puts into folders it shows. All of it is made
/// again when needed; anything else moves along.
const NOT_COPIED: [&str; 4] = ["vm.lock", "vm.lock.pid", "vm.lock.pid.new", ".DS_Store"];
/// How long measuring a folder may take.
pub(super) const MEASURE_LIMIT: Duration = Duration::from_secs(20);

/// A file of the account's disk as it was when looked at.
#[derive(Debug, Clone)]
pub(super) struct Original {
    name: OsString,
    length: u64,
    /// What it takes on its disk; holes take nothing.
    allocated: u64,
    identity: (u64, u64),
    modified: SystemTime,
}

impl Original {
    fn read(folder: &Path, name: &OsStr) -> io::Result<Self> {
        let file = open(folder, name)?;
        let metadata = file.metadata()?;
        Ok(Self {
            name: name.to_owned(),
            length: metadata.len(),
            allocated: disk::allocated_bytes(&file)?,
            identity: cm_platform::file_identity(&file)?,
            modified: metadata.modified()?,
        })
    }

    /// Whether nothing wrote to it in between.
    fn is_as_before(&self, before: &Self) -> bool {
        self.name == before.name
            && self.length == before.length
            && self.identity == before.identity
            && self.modified == before.modified
    }
}

/// What the account's disk consists of, by name. Fails for anything that is no plain file: a
/// copy without it would not be the whole folder.
pub(super) fn survey(folder: &Path) -> io::Result<Vec<Original>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if is_left_out(&name) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} is not a file of the account's Linux",
                    entry.path().display()
                ),
            ));
        }
        found.push(Original::read(folder, &name)?);
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

pub(super) fn total_allocated(originals: &[Original]) -> u64 {
    originals.iter().map(|original| original.allocated).sum()
}

/// Whether the folder still holds exactly what `before` says, untouched since.
pub(super) fn is_unchanged(folder: &Path, before: &[Original]) -> io::Result<bool> {
    let now = survey(folder)?;
    Ok(now.len() == before.len()
        && now
            .iter()
            .zip(before)
            .all(|(now, before)| now.is_as_before(before)))
}

/// Whether nothing changed the folder's files after `time`.
pub(super) fn is_untouched_since(folder: &Path, time: SystemTime) -> io::Result<bool> {
    match survey(folder) {
        // No move left what is no plain file.
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(false),
        found => Ok(found?.iter().all(|file| file.modified <= time)),
    }
}

/// Whether `copy` has a file for every original and no other, each as long.
pub(super) fn is_complete(copy: &Path, originals: &[Original]) -> io::Result<bool> {
    let found = survey(copy)?;
    Ok(found.len() == originals.len()
        && found.iter().zip(originals).all(|(found, original)| {
            found.name == original.name && found.length == original.length
        }))
}

/// Fails unless Linux can go on from `new` when `old` is gone: the two are different files, and
/// none is shorter than when it was copied, which Linux never makes them.
pub(super) fn check_replacement(new: &Path, old: &Path) -> io::Result<()> {
    for original in survey(old)? {
        if !NEEDED.iter().any(|name| original.name == *name) {
            continue;
        }
        let copy = Original::read(new, &original.name)?;
        if copy.identity == original.identity {
            return Err(invalid(format!(
                "{} and {} are the same folder",
                new.display(),
                old.display()
            )));
        }
        if copy.length < original.length {
            return Err(invalid(format!(
                "{} is shorter than the original",
                new.join(&original.name).display()
            )));
        }
    }
    Ok(())
}

/// Gives `target` files that share the originals' blocks. `false` when the file system cannot;
/// what is in `target` then is to be deleted.
pub(super) fn clone_all(from: &Path, target: &Path, originals: &[Original]) -> io::Result<bool> {
    for original in originals {
        let copy = target.join(&original.name);
        if !disk::clone_file(&from.join(&original.name), &copy)? {
            return Ok(false);
        }
    }
    flush_folder(target)?;
    Ok(true)
}

/// Copies the originals to `target`, which has none of them yet, and waits until they are on
/// its disk. Answers what was written, in the same order.
pub(super) fn copy_all(
    from: &Path,
    target: &Path,
    originals: &[Original],
    step: Step<'_>,
) -> io::Result<Vec<Contents>> {
    let mut written = Vec::with_capacity(originals.len());
    for original in originals {
        let source = open(from, &original.name)?;
        if cm_platform::file_identity(&source)? != original.identity {
            return Err(changed());
        }
        let copy = disk::create_copy(&target.join(&original.name))?;
        written.push(disk::copy_contents(&source, &copy, &mut *step)?);
    }
    flush_folder(target)?;
    Ok(written)
}

/// Whether what is on the disk now is what [`copy_all`] wrote, by reading it back past the
/// system's cache.
pub(super) fn are_as_written(
    target: &Path,
    originals: &[Original],
    written: &[Contents],
    step: Step<'_>,
) -> io::Result<bool> {
    for (original, expected) in originals.iter().zip(written) {
        let path = target.join(&original.name);
        let copy = disk::open_uncached(&path)?;
        let found = disk::read_contents(&copy, &mut *step)?;
        if found != *expected || found.length != original.length {
            tracing::error!(path = %path.display(), "a copied file differs from the original");
            return Ok(false);
        }
        let allocated = disk::allocated_bytes(&copy)?;
        if allocated > original.allocated.saturating_mul(2) {
            tracing::warn!(
                path = %path.display(),
                allocated,
                original = original.allocated,
                "a copied file takes much more room than the original"
            );
        }
    }
    Ok(originals.len() == written.len())
}

/// Waits until everything written to the files so far is on their disk. Linux may run from
/// them, and take away a log meanwhile.
pub(super) fn flush_files(folder: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() || is_left_out(&entry.file_name()) {
            continue;
        }
        match flush_file(&entry.path()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            flushed => flushed?,
        }
    }
    flush_folder(folder)
}

#[cfg(unix)]
fn flush_file(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

/// Only who may write to a file can flush it. While Linux runs it holds its files itself, and
/// flushes them as it needs.
#[cfg(windows)]
fn flush_file(path: &Path) -> io::Result<()> {
    const SHARING_VIOLATION: i32 = 32;
    match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(file) => file.sync_all(),
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Waits until the names in the folder are on its disk.
#[cfg(unix)]
pub(super) fn flush_folder(folder: &Path) -> io::Result<()> {
    gate::check_flush(folder)?;
    File::open(folder)?.sync_all()
}

/// NTFS keeps changes of names in order: the next flush of a file on the volume, such as of the
/// marker, writes them too.
#[cfg(windows)]
pub(super) fn flush_folder(folder: &Path) -> io::Result<()> {
    gate::check_flush(folder)?;
    std::fs::metadata(folder).map(drop)
}

/// What deleting the folder frees, as far as it can be told: blocks other files share stay.
pub(super) fn freed_by_deleting(folder: &Path) -> u64 {
    cm_platform::DiskMeter::new(MEASURE_LIMIT).measure(folder, cm_platform::Count::Private)
}

/// Deletes the folder's files one by one, calling `between` after each, then the folder. The
/// marker of a move goes last, as it says whose files these are.
pub(super) fn erase(folder: &Path, mut between: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && !marker::is_marker(&entry.file_name()) {
            std::fs::remove_file(entry.path())?;
            between()?;
        }
    }
    std::fs::remove_dir_all(folder)
}

fn open(folder: &Path, name: &OsStr) -> io::Result<File> {
    cm_platform::open_without_links(&folder.join(name))
}

fn is_left_out(name: &OsStr) -> bool {
    marker::is_marker(name) || NOT_COPIED.iter().any(|left_out| name == *left_out)
}

/// Something wrote to the original while it was being copied.
pub(super) fn changed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the original changed meanwhile")
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
