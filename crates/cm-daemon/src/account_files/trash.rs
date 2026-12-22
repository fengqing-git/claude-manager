//! The trash of a place. A folder that is to go is renamed into it first: on the same disk that
//! happens whole or not at all, and can be undone until the database is changed. Another computer
//! may use the trash too, so nothing in it goes only because this one does not know it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cm_instance::DiskLocation;
use cm_model::InstanceId;
use cm_platform::is_reparse;
use jiff::Timestamp;

use crate::errors::Chain;
use crate::handlers::instances::erase;

const TRASH: &str = ".trash";

/// In every folder that a move under way has a part in (`crate::disk_move`).
const MOVE_MARKER: &str = ".cm-move.json";

/// A folder that is out of the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Moved {
    pub(super) from: PathBuf,
    pub(super) to: PathBuf,
}

/// What became of a folder that was to go.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Taken {
    Moved(Moved),
    /// The place is there, and has no such folder.
    Nothing,
    /// The folder is there but is not what was meant.
    NotOurs,
    /// The place is not there, or not any more.
    Away,
}

/// What an account's folder is called in a trash.
pub(super) fn name(account: InstanceId, at: Timestamp) -> String {
    format!("{account}-{}", at.as_millisecond())
}

/// The account whose folder is called `name` in a trash, and when it was put there in
/// milliseconds; `None` for what Claude Manager did not put there.
fn parsed(name: &str) -> Option<(InstanceId, i64)> {
    let (account, stamp) = name.rsplit_once('-')?;
    let is_number = stamp.bytes().all(|byte| byte.is_ascii_digit());
    let at = is_number.then(|| stamp.parse::<i64>().ok())??;
    let id = account.parse::<InstanceId>().ok()?;
    (id.to_string() == account).then_some((id, at))
}

/// The account whose folder is called `name` in a trash.
pub(super) fn account_of(name: &str) -> Option<InstanceId> {
    parsed(name).map(|(account, _)| account)
}

/// How the folder called `name` in the trash of a place is written down.
pub(super) fn written(name: &str) -> String {
    format!("{TRASH}/{name}")
}

/// Whether `folder`, as it is written down, is out of the way in the trash already.
pub(super) fn is_trashed(folder: &str) -> bool {
    name_of(folder).is_some()
}

fn name_of(folder: &str) -> Option<&str> {
    folder.strip_prefix(TRASH)?.strip_prefix('/')
}

/// Moves `folder` of `place` into the trash there, as `name`, if it `is_ours`. Blocking, and not to
/// be given up on: the rename may still happen.
pub(super) fn take(
    place: &DiskLocation,
    folder: &str,
    name: &str,
    is_ours: impl FnOnce(&Path) -> io::Result<bool>,
) -> io::Result<Taken> {
    if place.check().is_err() {
        return Ok(Taken::Away);
    }
    match into_trash(place, folder, name, is_ours) {
        Ok(Taken::Moved(moved)) => Ok(Taken::Moved(moved)),
        // Nothing is found on a disk that is gone, whatever the system says about it.
        _ if place.check().is_err() => Ok(Taken::Away),
        outcome => outcome,
    }
}

fn into_trash(
    place: &DiskLocation,
    folder: &str,
    name: &str,
    is_ours: impl FnOnce(&Path) -> io::Result<bool>,
) -> io::Result<Taken> {
    let from = place.root.join(folder);
    if !is_folder(&from)? {
        return Ok(Taken::Nothing);
    }
    if !is_ours(&from)? {
        return Ok(Taken::NotOurs);
    }
    let to = made(place)?.join(name);
    crate::folder_move::rename_when_free(&from, &to)?;
    Ok(Taken::Moved(Moved { from, to }))
}

/// What became of a trashed disk whose account was not deleted after all.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Restored {
    Back,
    /// The account has a folder there again.
    HasOne,
    /// It may not be a disk the account needs.
    Unclear,
}

/// Puts the disk of `account` back from the trash of `place`, if the account `needs` it. Blocking.
pub(super) fn restore(
    place: &DiskLocation,
    account: InstanceId,
    trashed: &Path,
    needs: impl FnOnce(&Path) -> io::Result<bool>,
) -> io::Result<Restored> {
    let folder = place.root.join(account.to_string());
    if is_folder(&folder)? {
        return Ok(Restored::HasOne);
    }
    if !needs(trashed)? {
        return Ok(Restored::Unclear);
    }
    crate::folder_move::rename_when_free(trashed, &folder)?;
    Ok(Restored::Back)
}

/// Whether a move had a part in `folder`. Blocking.
pub(super) fn is_marked(folder: &Path) -> io::Result<bool> {
    folder.join(MOVE_MARKER).try_exists()
}

/// Whether a real folder is at `path`; anything else there is an error.
pub(super) fn is_folder(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !is_reparse(&metadata) => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{} is not a folder", path.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// The trash of `place`, made when it is missing, and nothing around it.
fn made(place: &DiskLocation) -> io::Result<PathBuf> {
    let trash = place.root.join(TRASH);
    if !is_folder(&trash)?
        && let Err(error) = cm_platform::create_private_dir_new(&trash)
        // Another deletion may have been faster.
        && !is_folder(&trash)?
    {
        return Err(io::Error::other(error));
    }
    cm_platform::check_private_directory(&trash)?;
    Ok(trash)
}

/// The accounts' folders put into the trash of `place` before `before`, with their accounts.
/// Blocking. `None` when the place is not there.
pub(super) fn list(place: &DiskLocation, before: Timestamp) -> Option<Vec<(InstanceId, PathBuf)>> {
    let trash = place.root.join(TRASH);
    let found = cm_platform::check_private_directory(&trash).and_then(|()| {
        let mut found = Vec::new();
        for entry in fs::read_dir(&trash)? {
            let entry = entry?;
            let named = entry.file_name().to_str().and_then(parsed);
            if let Some((account, at)) = named
                && at < before.as_millisecond()
                && is_folder(&entry.path()).unwrap_or(false)
            {
                found.push((account, entry.path()));
            }
        }
        Ok(found)
    });
    match found {
        Ok(found) => Some(found),
        Err(_) if place.check().is_err() => None,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(error = %Chain(&error), "could not look into the trash of a folder for disks");
            }
            Some(Vec::new())
        }
    }
}

/// What became of a disk in the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Erased {
    Gone,
    /// Something of it is still there.
    Remains,
    /// Its place is not there, or not any more.
    Away,
}

/// Erases the disk of `account` that is written down as `folder` in the trash of `place`.
/// Blocking.
pub(super) fn erase_written(place: &DiskLocation, account: InstanceId, folder: &str) -> Erased {
    if place.check().is_err() {
        return Erased::Away;
    }
    let is_gone = name_of(folder)
        .filter(|name| parsed(name).is_some_and(|(id, _)| id == account))
        .is_some_and(|name| erase_in(&place.root.join(TRASH), name).unwrap_or(false));
    // Nothing is found on a disk that is gone, whatever the system says about it.
    if place.check().is_err() {
        Erased::Away
    } else if is_gone {
        Erased::Gone
    } else {
        Erased::Remains
    }
}

fn erase_in(trash: &Path, name: &str) -> io::Result<bool> {
    let path = trash.join(name);
    if is_folder(trash)? && is_folder(&path)? {
        erase(&path);
    }
    is_folder(&path).map(|is_there| !is_there)
}

/// Removes the folder of `place` itself once nothing is left in it but what Claude Manager keeps
/// there. Blocking. Only an empty folder can go this way, so whatever else is there stays.
pub(super) fn remove_empty_place(place: &DiskLocation) {
    if place.check().is_err() {
        return;
    }
    let _ = fs::remove_file(place.root.join(TRASH).join(".DS_Store"));
    let _ = fs::remove_dir(place.root.join(TRASH));
    let Ok(entries) = fs::read_dir(&place.root) else {
        return;
    };
    let is_empty = entries
        .map(|entry| entry.map(|entry| entry.file_name()))
        .all(|name| name.is_ok_and(|name| name == "location.json" || name == ".DS_Store"));
    if !is_empty {
        return;
    }
    for name in [".DS_Store", "location.json"] {
        let _ = fs::remove_file(place.root.join(name));
    }
    if let Err(error) = fs::remove_dir(&place.root) {
        tracing::warn!(error = %Chain(&error), "could not remove an empty folder for disks");
    }
}

#[cfg(test)]
#[path = "trash_tests.rs"]
mod tests;
