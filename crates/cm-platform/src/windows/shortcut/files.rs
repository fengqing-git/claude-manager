//! Changing command files: writing a fresh copy next to one, and moving copies into and out of
//! place, also while an old copy is running. Windows keeps a running program's file from
//! being replaced or deleted, but not from being renamed.
#![allow(unsafe_code)]

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

use crate::path_list::{self, NEW, RETIRED};
use crate::windows::security::wide;

/// Copies `program` into a new temporary file next to `link`. Written through a handle of
/// its own, the copy gets the folder's inherited permissions and none of the program's
/// alternate streams, such as a download's zone mark.
pub(super) fn write_copy(link: &Path, program: &Path) -> io::Result<PathBuf> {
    let mut source = File::open(program)?;
    if !source.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the program is not a file",
        ));
    }
    let temporary = temporary_path(link, NEW);
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = io::copy(&mut source, &mut copy).and_then(|_| copy.sync_all());
    drop(copy);
    match written {
        Ok(()) => Ok(temporary),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Renames `temporary` to `link`, failing with `AlreadyExists` when something is there.
pub(super) fn put_in_place(temporary: &Path, link: &Path) -> io::Result<()> {
    move_file(temporary, link, false)
}

/// Replaces `link` with `temporary` in one step, or, while the old copy runs, renames the
/// old copy out of the way first and deletes it when it can.
pub(super) fn replace(temporary: &Path, link: &Path) -> io::Result<()> {
    match move_file(temporary, link, true) {
        Err(error) if is_in_use(&error) => {}
        other => return other,
    }
    let retired = retire(link)?;
    if let Err(error) = move_file(temporary, link, false) {
        let _ = move_file(&retired, link, false);
        return Err(error);
    }
    let _ = fs::remove_file(&retired);
    Ok(())
}

/// Deletes `link`; a running copy is renamed out of the way and deleted when it can be.
/// Returns whether anything was there.
pub(super) fn delete(link: &Path) -> io::Result<bool> {
    match fs::remove_file(link) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) if is_in_use(&error) => {
            let retired = retire(link)?;
            let _ = fs::remove_file(&retired);
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

/// How Windows refuses to replace or delete the file of a running program.
fn is_in_use(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
    )
}

/// Renames `link` to a hidden name that [`super::prepare_link_dir`] tidies up later.
fn retire(link: &Path) -> io::Result<PathBuf> {
    let retired = temporary_path(link, RETIRED);
    move_file(link, &retired, false)?;
    Ok(retired)
}

/// A hidden name next to `link` that no other change uses.
fn temporary_path(link: &Path, purpose: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let suffix = format!(
        "{}-{nanos}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let name = link
        .file_name()
        .map_or_else(|| "command".into(), |name| name.to_string_lossy());
    link.with_file_name(path_list::temporary_name(&name, purpose, &suffix))
}

/// Renames a file within its volume. Without `replace`, an existing `to` fails the rename
/// with `AlreadyExists`. A reparse point is renamed itself, never what it leads to.
fn move_file(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let from = wide(from.as_os_str())?;
    let to = wide(to.as_os_str())?;
    let flags = if replace {
        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
    } else {
        MOVEFILE_WRITE_THROUGH
    };
    // SAFETY: both names are NUL-terminated and outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_without_replacing_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.exe");
        let b = dir.path().join("b.exe");
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let error = put_in_place(&a, &b).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        replace(&a, &b).unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"a");
        assert!(!a.exists());
        assert!(delete(&b).unwrap());
        assert!(!delete(&b).unwrap());
    }

    #[test]
    fn temporary_names_are_hidden_and_unique() {
        let link = Path::new(r"C:\bin\claude1.exe");
        let first = temporary_path(link, NEW);
        let second = temporary_path(link, NEW);
        assert_ne!(first, second);
        assert_eq!(first.parent(), link.parent());
        let name = first.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with(".claude1.exe.claude-manager-new-"),
            "{name}"
        );
        assert!(path_list::is_leftover(name));
    }

    #[test]
    fn copies_the_program_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("cm.exe");
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
        fs::write(&program, &data).unwrap();
        let link = dir.path().join("claude1.exe");
        let temporary = write_copy(&link, &program).unwrap();
        assert_eq!(fs::read(&temporary).unwrap(), data);
        put_in_place(&temporary, &link).unwrap();
        assert_eq!(fs::read(&link).unwrap(), data);
        assert!(write_copy(&link, dir.path()).is_err());
    }
}
