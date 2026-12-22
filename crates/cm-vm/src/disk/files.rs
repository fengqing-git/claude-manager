//! The files of a copy: made for this user alone, and opened to read what is really on the disk.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use super::is_clone_unsupported;
use crate::sys;

/// A new, empty file only this user can open. A Mac writes it past the system's cache.
pub fn create_copy(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    cm_platform::protect_private_file(path, &file)?;
    #[cfg(target_os = "macos")]
    super::macos::skip_cache(&file)?;
    Ok(file)
}

/// For reading what is really on the disk, past the system's cache. Follows no links. Windows
/// refuses most reads through it: leave them to [`read_contents`](super::read_contents) and
/// [`copy_contents`](super::copy_contents).
pub fn open_uncached(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        super::windows::open_uncached(path)
    }
    #[cfg(not(windows))]
    {
        let file = cm_platform::open_without_links(path)?;
        #[cfg(target_os = "macos")]
        super::macos::skip_cache(&file)?;
        Ok(file)
    }
}

/// Makes `target` a copy only this user can open, which shares the room of `source` until one of
/// them changes, and waits until it is on the disk. `Ok(false)` where the file system cannot
/// clone.
pub fn clone_file(source: &Path, target: &Path) -> io::Result<bool> {
    match sys::clone_file(source, target) {
        Ok(()) => {}
        Err(error) if is_clone_unsupported(&error) => return Ok(false),
        Err(error) => return Err(error),
    }
    // A clone has the permissions of its source.
    let file = cm_platform::open_without_links(target)?;
    cm_platform::protect_private_file(target, &file)?;
    file.sync_all()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_copy_is_empty_private_and_never_replaces_a_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("copy.img");
        let file = create_copy(&path).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        cm_platform::check_private_file(&file).unwrap();
        let error = create_copy(&path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn only_plain_files_are_opened() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("disk.img");
        std::fs::write(&path, b"linux").unwrap();
        assert!(open_uncached(&path).is_ok());
        assert!(open_uncached(directory.path()).is_err());
        #[cfg(unix)]
        {
            let link = directory.path().join("link.img");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(open_uncached(&link).is_err());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_clone_holds_the_same_and_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.img");
        std::fs::write(&source, b"linux").unwrap();
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o444)).unwrap();
        let _held = File::open(&source).unwrap();
        let clone = directory.path().join("clone.img");
        assert!(clone_file(&source, &clone).unwrap());
        assert_eq!(std::fs::read(&clone).unwrap(), b"linux");
        let mode = std::fs::metadata(&clone).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let error = clone_file(&source, &clone).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_file_system_that_cannot_clone_says_so() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.img");
        std::fs::write(&source, b"linux").unwrap();
        let clone = directory.path().join("clone.img");
        assert!(!clone_file(&source, &clone).unwrap());
        assert!(!clone.exists());
    }
}
