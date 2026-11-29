//! Whether this daemon still runs the program installed on disk. Updating the app replaces the
//! program while the daemon keeps running the old one, which macOS then no longer trusts (the
//! Keychain refuses it without asking); clients see that in the handshake and replace it.

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The program file this daemon started from.
#[derive(Debug)]
pub(crate) struct ProgramFile {
    path: PathBuf,
    started: Stamp,
}

/// What changes when a file is replaced or rewritten. Not the change time: adding an extended
/// attribute changes it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

impl ProgramFile {
    /// The running program as it is on disk now; `None` when it cannot be found.
    pub(crate) fn current() -> Option<Self> {
        Self::at(std::env::current_exe().ok()?)
    }

    pub(crate) fn at(path: PathBuf) -> Option<Self> {
        let started = stamp(&path)?;
        Some(Self { path, started })
    }

    /// Whether the file at the program's path is no longer the one this daemon started from:
    /// replaced, rewritten, or gone.
    pub(crate) fn is_replaced(&self) -> bool {
        stamp(&self.path) != Some(self.started)
    }
}

#[cfg(unix)]
fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Stamp {
        device: metadata.dev(),
        inode: metadata.ino(),
        size: metadata.size(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
    })
}

#[cfg(windows)]
fn stamp(path: &Path) -> Option<Stamp> {
    use std::os::windows::fs::MetadataExt;
    let file = std::fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let (device, inode) = cm_platform::file_identity(&file).ok()?;
    let time = metadata.last_write_time();
    Some(Stamp {
        device,
        inode,
        size: metadata.file_size(),
        modified: ((time >> 32) as i64, (time & 0xffff_ffff) as i64),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, SystemTime};

    use super::*;

    #[test]
    fn notices_an_update_but_not_a_new_attribute() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("cm-daemon");
        std::fs::write(&path, b"old program").unwrap();
        let program = ProgramFile::at(path.clone()).unwrap();
        assert!(!program.is_replaced());

        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(!program.is_replaced(), "metadata alone is not an update");

        // An installer writes the new program next to the old one and moves it into place.
        let update = dir.path().join("cm-daemon.new");
        std::fs::write(&update, b"new program").unwrap();
        std::fs::rename(&update, &path).unwrap();
        assert!(program.is_replaced());
    }

    #[test]
    fn notices_a_program_rewritten_in_place_or_removed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("cm-daemon");
        std::fs::write(&path, b"old program").unwrap();
        let program = ProgramFile::at(path.clone()).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        file.set_modified(later).unwrap();
        assert!(program.is_replaced());

        let gone = ProgramFile::at(path.clone()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(gone.is_replaced());
    }
}
