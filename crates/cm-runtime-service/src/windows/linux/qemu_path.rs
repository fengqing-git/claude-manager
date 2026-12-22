//! What QEMU opens at a path on its command line. It reads that line in the computer's ANSI code
//! page, where Windows swaps a character the page lacks for a similar one or `?`, so such a path
//! leads nowhere, or to something else with that name. A link with that name, which some people
//! make for programs like it, still leads to the right file.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use crate::linux_location_policy::{self as policy, Refusal};
use crate::windows::permissions;

/// As many as Windows follows in one path.
const MAX_LINKS: usize = 63;

/// A file or folder, whatever its name.
type Identity = (u64, u64);

/// Refuses `path`, which the caller holds open, unless QEMU opens the same file there. Only
/// `user` and administrators may be able to change what QEMU passes on its way: that is what
/// comes back, to stay open until QEMU exits.
pub(super) fn checked(path: &Path, user: &str) -> io::Result<Vec<File>> {
    let text = path.to_str().ok_or_else(|| refused(Refusal::Path))?;
    let read = cm_platform::read_in_code_page(text)?;
    if read == text {
        return Ok(Vec::new());
    }
    // QEMU ends a path at a comma that is not doubled, as only those of `text` are.
    let commas = |path: &str| path.matches(',').count();
    if commas(&read) != commas(text) {
        return Err(refused(Refusal::NotInCodePage));
    }
    follow(path, Path::new(&read), user)
}

/// Goes where `read` leads as Windows does for QEMU, one name and one link at a time. That must
/// be the file at `path`, for Windows too.
fn follow(path: &Path, read: &Path, user: &str) -> io::Result<Vec<File>> {
    let pinned = path
        .ancestors()
        .map(identity)
        .collect::<io::Result<HashSet<_>>>()?;
    let mut passed = Vec::new();
    let mut way = read.to_path_buf();
    let mut links = 0;
    while let Some(target) = next_link(&way, &pinned, user, &mut passed)? {
        links += 1;
        if links > MAX_LINKS {
            return Err(refused(Refusal::Elsewhere));
        }
        way = target;
    }
    let opened = cm_platform::file_identity(&File::open(read)?)?;
    if [identity(&way)?, opened] != [identity(path)?; 2] {
        return Err(refused(Refusal::Elsewhere));
    }
    Ok(passed)
}

/// Judges and holds everything on `way` that is not one of the `pinned` folders, down to the
/// first link. The answer is where `way` goes on from there, if there is one.
fn next_link(
    way: &Path,
    pinned: &HashSet<Identity>,
    user: &str,
    passed: &mut Vec<File>,
) -> io::Result<Option<PathBuf>> {
    let mut steps: Vec<&Path> = way.ancestors().collect();
    steps.reverse();
    for step in steps {
        if pinned.contains(&identity(step)?) {
            continue;
        }
        let object = open(step, FILE_GENERIC_READ)?;
        let is_drive = step.parent().is_none();
        policy::above(&permissions::read_access(&object)?, user, is_drive).map_err(refused)?;
        let is_link = object.metadata()?.file_type().is_symlink();
        passed.push(object);
        if is_link {
            let mut target = step
                .parent()
                .unwrap_or(step)
                .join(std::fs::read_link(step)?);
            target.extend(way.strip_prefix(step).map_err(io::Error::other)?);
            return Ok(Some(target));
        }
    }
    Ok(None)
}

fn identity(path: &Path) -> io::Result<Identity> {
    cm_platform::file_identity(&open(path, FILE_READ_ATTRIBUTES)?)
}

/// Opens what has this name, a link itself and not what it leads to. With `FILE_GENERIC_READ` it
/// can't be renamed or deleted while open.
fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

fn refused(refusal: Refusal) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, refusal)
}

#[cfg(test)]
#[path = "qemu_path_tests.rs"]
mod tests;
