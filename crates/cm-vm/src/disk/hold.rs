//! Keeping a VM off a disk while something else works on it.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// Keeps a VM from starting on a disk while it lives.
#[must_use = "the disk is held only while this lives"]
#[derive(Debug)]
pub struct DiskHold {
    _file: File,
}

/// Holds the disk in the folder `vm`; `None` while a VM has it open. Others can still read it.
pub fn hold_disk(vm: &Path) -> io::Result<Option<DiskHold>> {
    Ok(open(vm)?.map(|file| DiskHold { _file: file }))
}

/// The lock a VM's helper takes before it starts QEMU, which keeps it for as long as it runs.
#[cfg(unix)]
fn open(vm: &Path) -> io::Result<Option<File>> {
    use std::fs::TryLockError;
    use std::os::unix::fs::OpenOptionsExt;

    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(vm.join("vm.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// QEMU opens the disk for writing, which nobody can while this is open, nor the other way round.
#[cfg(windows)]
fn open(vm: &Path) -> io::Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;

    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let opened = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(vm.join("disk.img"));
    match opened {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::open_uncached;

    #[test]
    fn a_held_disk_can_still_be_read() {
        let directory = tempfile::tempdir().unwrap();
        let disk = directory.path().join("disk.img");
        std::fs::write(&disk, b"linux").unwrap();
        let hold = hold_disk(directory.path()).unwrap();
        assert!(hold.is_some());
        assert!(open_uncached(&disk).is_ok());
        assert_eq!(std::fs::read(&disk).unwrap(), b"linux");
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_is_held_by_one_at_a_time() {
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let first = hold_disk(directory.path()).unwrap();
        assert!(first.is_some());
        assert!(hold_disk(directory.path()).unwrap().is_none());
        drop(first);
        // Another test starting a process holds a copy of every descriptor until its exec.
        let deadline = Instant::now() + Duration::from_secs(5);
        while hold_disk(directory.path()).unwrap().is_none() {
            assert!(Instant::now() < deadline, "the disk was let go");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_disk_whose_vm_has_the_lock_is_not_held() {
        use nix::fcntl::{Flock, FlockArg};

        let directory = tempfile::tempdir().unwrap();
        let lock = File::create(directory.path().join("vm.lock")).unwrap();
        let _vm = Flock::lock(lock, FlockArg::LockExclusiveNonblock).unwrap();
        assert!(hold_disk(directory.path()).unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_held_disk_cannot_be_opened_for_writing_nor_a_written_one_held() {
        let directory = tempfile::tempdir().unwrap();
        let disk = directory.path().join("disk.img");
        std::fs::write(&disk, b"linux").unwrap();
        let open_to_write = || OpenOptions::new().write(true).open(&disk);
        let hold = hold_disk(directory.path()).unwrap();
        assert!(hold.is_some());
        assert!(open_to_write().is_err());
        drop(hold);
        let vm = open_to_write().unwrap();
        assert!(hold_disk(directory.path()).unwrap().is_none());
        drop(vm);
        assert!(hold_disk(directory.path()).unwrap().is_some());
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_without_a_disk_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let error = hold_disk(directory.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
