//! A browser's cookie database copied with its `-wal` (and `-journal`) into a private temporary
//! folder and read there (QUOTAS 9.10): SQLite never opens the browser's own files, and the
//! copy is removed as soon as it was read, also when reading fails.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

/// All files of one store together; a larger store is skipped rather than copied.
const MAX_STORE_BYTES: u64 = 256 * 1024 * 1024;
const SIDE_SUFFIXES: [&str; 2] = ["-wal", "-journal"];

/// `path` with `suffix` after its file name (`Cookies-wal`).
pub(super) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Runs `read` on a read-only connection to a private copy of `store`; `None` when the store is
/// not there, cannot be copied (a browser holding it locked on Windows), or is not the database
/// `read` expects. Blocking.
pub(super) fn read_copy<T>(
    store: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Option<T> {
    if !store.is_file() {
        return None;
    }
    let folder = private_folder()
        .inspect_err(
            |error| tracing::debug!(kind = ?error.kind(), "cookie copy folder unavailable"),
        )
        .ok()?;
    let copy = folder.path().join("store.sqlite");
    let mut budget = MAX_STORE_BYTES;
    if let Err(error) = copy_capped(store, &copy, &mut budget) {
        tracing::debug!(kind = ?error.kind(), "cookie store not copied");
        return None;
    }
    for suffix in SIDE_SUFFIXES {
        let side = beside(store, suffix);
        if side.is_file()
            && let Err(error) = copy_capped(&side, &beside(&copy, suffix), &mut budget)
        {
            tracing::debug!(kind = ?error.kind(), "cookie store journal not copied");
            return None;
        }
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let result = Connection::open_with_flags(&copy, flags).and_then(|connection| read(&connection));
    result
        .inspect_err(
            |error| tracing::debug!(code = ?error.sqlite_error_code(), "cookie store unreadable"),
        )
        .ok()
}

fn private_folder() -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("cm-cookies-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir()
}

/// Copies at most what is left of `budget`; the source stays shared for the browser.
fn copy_capped(source: &Path, target: &Path, budget: &mut u64) -> std::io::Result<()> {
    let input = open_shared(source)?;
    let mut output = File::create_new(target)?;
    let mut limited = input.take(*budget + 1);
    let copied = std::io::copy(&mut limited, &mut output)?;
    if copied > *budget {
        return Err(std::io::Error::other("cookie store too large"));
    }
    *budget -= copied;
    output.flush()
}

#[cfg(windows)]
fn open_shared(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

#[cfg(not(windows))]
fn open_shared(path: &Path) -> std::io::Result<File> {
    File::open(path)
}
