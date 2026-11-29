//! The backup file on disk: checked paths, size-capped reads, and private, atomic writes.
//! Everything here blocks.

use std::fs;
use std::io::{Read, Write};

use std::path::{Path, PathBuf};

use cm_proto::ApiError;

use super::error::{BackupError, Damage};

/// The largest backup accepted. Real ones take a few kilobytes.
pub(super) const MAX_FILE_LEN: u64 = 16 * 1024 * 1024;
const MAX_PATH_LEN: usize = 1024;
/// Characters of the file name kept in the temporary file's name, which must stay short.
const TEMPORARY_NAME_CHARS: usize = 64;

/// A backup file as a client named it: an absolute path to a file, without control
/// characters or `.` and `..` steps.
pub(super) fn checked_path(path: &str) -> Result<PathBuf, ApiError> {
    if !is_plain_absolute(path) {
        return Err(
            ApiError::invalid_request("the backup file must be given as an absolute path")
                .with_param("path", path.chars().take(MAX_PATH_LEN).collect::<String>()),
        );
    }
    Ok(PathBuf::from(path))
}

/// Absolute, at most 1024 bytes, without control characters or empty, `.`, or `..` steps.
#[cfg(unix)]
pub(crate) fn is_plain_absolute(path: &str) -> bool {
    path.len() <= MAX_PATH_LEN
        && !path.chars().any(char::is_control)
        && path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
        })
}

#[cfg(windows)]
pub(crate) fn is_plain_absolute(path: &str) -> bool {
    use std::path::{Component, Prefix};
    if path.len() > MAX_PATH_LEN
        || path.chars().any(char::is_control)
        || path.ends_with(['/', '\\'])
    {
        return false;
    }
    let mut parts = Path::new(path).components();
    if !matches!(parts.next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        || !matches!(parts.next(), Some(Component::RootDir))
    {
        return false;
    }
    let mut count = 0;
    for part in parts {
        let Component::Normal(name) = part else {
            return false;
        };
        let name = name.to_string_lossy();
        if name.is_empty() || name.contains(':') || name.ends_with(['.', ' ']) {
            return false;
        }
        count += 1;
    }
    count > 0
        && !path
            .replace('\\', "/")
            .split('/')
            .any(|p| p == "." || p == "..")
}

/// Whether anything, even a dangling link, has this name.
pub(super) fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Reads a whole backup file. Only a regular file of at most [`MAX_FILE_LEN`] bytes is read.
pub(super) fn read(path: &Path) -> Result<Vec<u8>, BackupError> {
    let file = cm_platform::open_without_links(path).map_err(|error| {
        // Folders and other non-files are refused while opening.
        if error.kind() == std::io::ErrorKind::InvalidInput {
            BackupError::Corrupt(Damage::NotAFile)
        } else {
            BackupError::file(path, error)
        }
    })?;
    let metadata = file
        .metadata()
        .map_err(|error| BackupError::file(path, error))?;
    if !metadata.is_file() {
        return Err(BackupError::Corrupt(Damage::NotAFile));
    }
    if metadata.len() > MAX_FILE_LEN {
        return Err(BackupError::Corrupt(Damage::TooLarge));
    }
    let mut contents = Vec::new();
    file.take(MAX_FILE_LEN + 1)
        .read_to_end(&mut contents)
        .map_err(|error| BackupError::file(path, error))?;
    if contents.len() as u64 > MAX_FILE_LEN {
        return Err(BackupError::Corrupt(Damage::TooLarge));
    }
    Ok(contents)
}

/// Writes a backup readable by the user only: into a hidden file next to `path` first, which
/// is then renamed into place, so a crash never leaves half a backup. Without `overwrite`, an
/// existing file is never replaced, not even one that appears in the meantime.
pub(super) fn write(path: &Path, contents: &[u8], overwrite: bool) -> Result<(), BackupError> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(BackupError::NotFound {
            path: path.to_owned(),
        });
    };
    let prefix: String = name
        .to_string_lossy()
        .chars()
        .take(TEMPORARY_NAME_CHARS)
        .collect();
    // The temporary file is created with mode 0600 and removed again when dropped unsaved.
    let mut temporary = tempfile::Builder::new()
        .prefix(&format!(".{prefix}."))
        .suffix(".tmp")
        .tempfile_in(dir)
        .map_err(|error| BackupError::file(dir, error))?;
    cm_platform::protect_private_file(temporary.path(), temporary.as_file())
        .map_err(|error| BackupError::file(path, error))?;
    let written = temporary
        .write_all(contents)
        .and_then(|()| temporary.as_file().sync_all());
    written.map_err(|error| BackupError::file(path, error))?;
    let persisted = if overwrite {
        temporary.persist(path)
    } else {
        temporary.persist_noclobber(path)
    };
    persisted
        .map(drop)
        .map_err(|error| BackupError::file(path, error.error))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn accepts_only_plain_absolute_paths() {
        assert!(checked_path("/Users/a/settings.cmbackup").is_ok());
        assert!(checked_path("/Users/a/My Backups/設定.cmbackup").is_ok());
        for bad in [
            "",
            "/",
            "settings.cmbackup",
            "~/settings.cmbackup",
            "/Users/a/",
            "/Users/a//x",
            "/Users/a/./x",
            "/Users/a/../x",
            "/Users/a/x\n",
        ] {
            assert!(checked_path(bad).is_err(), "{bad:?}");
        }
        assert!(checked_path(&format!("/{}", "x".repeat(MAX_PATH_LEN))).is_err());
    }

    #[test]
    fn writes_private_files_and_never_replaces_without_asking() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("settings.cmbackup");
        write(&path, b"first", false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);

        assert!(matches!(
            write(&path, b"second", false),
            Err(BackupError::Exists { .. })
        ));
        assert_eq!(fs::read(&path).unwrap(), b"first");
        write(&path, b"second", true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        let leftovers = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1, "no temporary files are left behind");

        let missing = dir.path().join("missing/settings.cmbackup");
        assert!(matches!(
            write(&missing, b"x", false),
            Err(BackupError::NotFound { .. })
        ));
    }

    #[test]
    fn reads_regular_files_up_to_the_limit() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("settings.cmbackup");
        fs::write(&path, b"contents").unwrap();
        assert_eq!(read(&path).unwrap(), b"contents");

        let large = fs::File::create(&path).unwrap();
        large.set_len(MAX_FILE_LEN + 1).unwrap();
        assert!(matches!(
            read(&path),
            Err(BackupError::Corrupt(Damage::TooLarge))
        ));
        assert!(matches!(
            read(dir.path()),
            Err(BackupError::Corrupt(Damage::NotAFile))
        ));
        assert!(matches!(
            read(&dir.path().join("missing")),
            Err(BackupError::NotFound { .. })
        ));

        let fifo = dir.path().join("fifo");
        let made =
            cm_platform::spawn_std_child(std::process::Command::new("/usr/bin/mkfifo").arg(&fifo))
                .unwrap()
                .wait()
                .unwrap();
        assert!(made.success());
        assert!(matches!(
            read(&fifo),
            Err(BackupError::Corrupt(Damage::NotAFile))
        ));
    }
}
