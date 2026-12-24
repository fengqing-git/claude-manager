//! Deleting one folder a clean-up set aside, the same way on every system: the folder is
//! found where it must be, with no link on the way, and every step is taken from a folder
//! held open, so that nothing is followed and nothing outside it is touched. With another disk
//! mounted anywhere in it, all of it stays. The mark that says it is being deleted goes last;
//! what cannot be deleted yet stays. The steps themselves are each system's (`unix.rs`,
//! `windows.rs`).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::time::Duration;

use super::Target;

/// Folders deeper than this are left as they are.
const MAX_DEPTH: usize = 256;

/// A folder held open, and what is done in it.
pub(super) trait Folder: Sized {
    /// Something else in a folder (a file, a link), held as it is removed.
    type Other;

    /// Tells one disk from another.
    type Disk: PartialEq;

    /// The folder at `path`, absolute, reached one folder at a time with no link, junction
    /// or other reparse point on the way.
    fn open(path: &Path) -> io::Result<Self>;

    /// The disk it is on: another than its parent's when that disk is mounted there.
    fn disk(&self) -> Self::Disk;

    /// The names in it, as they are now.
    fn names(&self) -> io::Result<Vec<OsString>>;

    /// What `name` in it is, opened without following it.
    fn entry(&self, name: &OsStr) -> io::Result<Entry<Self>>;

    /// Removes `name`, opened as `entry`; a folder must be empty by then.
    fn remove(&self, name: &OsStr, entry: Entry<Self>) -> io::Result<()>;
}

pub(super) enum Entry<F: Folder> {
    Missing,
    Folder(F),
    Other(F::Other),
}

#[derive(Debug)]
pub(super) enum Outcome {
    /// It is gone, or was already.
    Gone,
    /// So many names in it are left, for the next clean-up.
    Left(usize),
    /// It is not a folder of its own where it must be, or not marked, or another disk is mounted
    /// in it: nothing was deleted.
    Refused(io::Error),
}

/// Whether `target` in `worktrees` can be deleted here: as [`clear`] finds it. Blocking.
pub(super) fn probe<F: Folder>(worktrees: &Path, target: &Target) -> io::Result<()> {
    let parent = F::open(worktrees)?;
    match found(&parent, target)? {
        Some(_) => Ok(()),
        None => Err(io::ErrorKind::NotFound.into()),
    }
}

/// Fails when Linux, which goes through links on the way, must not delete `target` in
/// `worktrees` either: to it a disk mounted there is one more folder. Blocking.
pub(super) fn probe_for_linux<F: Folder>(worktrees: &Path, target: &Target) -> io::Result<()> {
    let parent = F::open(&worktrees.canonicalize()?)?;
    match entry(&parent, OsStr::new(&target.name))? {
        Entry::Folder(folder) => check_disk(&folder, 0, &|| false),
        // It leaves these as they are.
        Entry::Missing | Entry::Other(_) => Ok(()),
    }
}

/// Deletes `target` in `worktrees`, going through it again after each of `pauses` while
/// something in it cannot be deleted yet; stops before the next name once `is_stopped`.
/// Blocking.
pub(super) fn clear<F: Folder>(
    worktrees: &Path,
    target: &Target,
    pauses: &[Duration],
    is_stopped: &dyn Fn() -> bool,
) -> Outcome {
    let folder = F::open(worktrees).and_then(|parent| {
        let folder = found(&parent, target)?;
        Ok((parent, folder))
    });
    let (parent, folder) = match folder {
        Ok((parent, Some(folder))) => (parent, folder),
        Ok((_, None)) => return Outcome::Gone,
        Err(error) => return Outcome::Refused(error),
    };
    match check_disk(&folder, 0, is_stopped) {
        Ok(()) => {}
        Err(_) if is_stopped() => return Outcome::Left(1),
        Err(error) => return Outcome::Refused(error),
    }
    let mark = target.mark.as_deref().map(OsStr::new);
    let mut pauses = pauses.iter();
    loop {
        let left = empty(&folder, mark, 0, is_stopped);
        if left == 0 {
            break;
        }
        match pauses.next() {
            Some(pause) if !is_stopped() => std::thread::sleep(*pause),
            _ => return Outcome::Left(left),
        }
    }
    if let Some(mark) = mark
        && !remove(&folder, mark, 0, is_stopped)
    {
        return Outcome::Left(1);
    }
    match parent.remove(OsStr::new(&target.name), Entry::Folder(folder)) {
        Ok(()) => Outcome::Gone,
        Err(_) => Outcome::Left(1),
    }
}

/// `target` in `parent`, a folder of its own, marked when it must be; `None` when it is not
/// there.
fn found<F: Folder>(parent: &F, target: &Target) -> io::Result<Option<F>> {
    let folder = match entry(parent, OsStr::new(&target.name))? {
        Entry::Missing => return Ok(None),
        Entry::Folder(folder) => folder,
        Entry::Other(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "it is not a folder of its own",
            ));
        }
    };
    if let Some(mark) = &target.mark
        && matches!(folder.entry(OsStr::new(mark))?, Entry::Missing)
    {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "it is not marked as being deleted",
        ));
    }
    Ok(Some(folder))
}

/// What `name` in `folder` is. One on another disk is an error: someone mounted that disk there,
/// and no clean-up set aside what is on it.
fn entry<F: Folder>(folder: &F, name: &OsStr) -> io::Result<Entry<F>> {
    match folder.entry(name)? {
        Entry::Folder(inner) if inner.disk() != folder.disk() => Err(io::Error::new(
            io::ErrorKind::CrossesDevices,
            "another disk is mounted in it",
        )),
        entry => Ok(entry),
    }
}

/// Fails when another disk is mounted in `folder`, however deep, and when that cannot be told.
/// Folders that nobody may open do not count: nothing in them is deleted either.
fn check_disk<F: Folder>(
    folder: &F,
    depth: usize,
    is_stopped: &dyn Fn() -> bool,
) -> io::Result<()> {
    if is_stopped() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    for name in folder.names()? {
        match entry(folder, &name) {
            Ok(Entry::Folder(inner)) if depth < MAX_DEPTH => {
                check_disk(&inner, depth + 1, is_stopped)?;
            }
            Err(error) if error.kind() != io::ErrorKind::PermissionDenied => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Deletes what `folder` holds but `keep`: how many of its names are left.
fn empty<F: Folder>(
    folder: &F,
    keep: Option<&OsStr>,
    depth: usize,
    is_stopped: &dyn Fn() -> bool,
) -> usize {
    let Ok(names) = folder.names() else {
        return 1;
    };
    names
        .iter()
        .filter(|name| Some(name.as_os_str()) != keep)
        .filter(|name| is_stopped() || !remove(folder, name, depth, is_stopped))
        .count()
}

/// Deletes `name` in `folder`, everything it holds first; whether it is gone.
fn remove<F: Folder>(
    folder: &F,
    name: &OsStr,
    depth: usize,
    is_stopped: &dyn Fn() -> bool,
) -> bool {
    let Ok(entry) = entry(folder, name) else {
        return false;
    };
    if let Entry::Folder(inner) = &entry
        && (depth >= MAX_DEPTH || empty(inner, None, depth + 1, is_stopped) > 0)
    {
        return false;
    }
    folder.remove(name, entry).is_ok()
}
