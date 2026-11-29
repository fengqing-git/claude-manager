//! One running VM per account, for as long as its QEMU lives.
//!
//! QEMU inherits the locked descriptor, so the lock outlives a helper that was killed outright.
//! A later helper may then find an orphaned QEMU still running on the disk: starting a second
//! one would corrupt it, so the orphan is stopped first.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

const ORPHAN_STOP_TIMEOUT: Duration = Duration::from_secs(3);

pub(crate) struct VmLock {
    file: File,
    record: PathBuf,
}

impl VmLock {
    /// Takes the lock at `path`, stopping an orphaned QEMU of ours when one holds it.
    pub(crate) fn acquire(path: &Path, qemu: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)?;
        let mut record = path.as_os_str().to_owned();
        record.push(".pid");
        let lock = Self {
            file,
            record: PathBuf::from(record),
        };
        if !lock.try_lock()? {
            lock.stop_orphan(qemu)?;
            let deadline = Instant::now() + ORPHAN_STOP_TIMEOUT;
            while !lock.try_lock()? {
                if Instant::now() >= deadline {
                    return Err(busy());
                }
                sleep(Duration::from_millis(20));
            }
        } else if lock.recorded_orphan(qemu).is_some() {
            // The lock was free although the VM before this one still runs: never two on a disk.
            lock.stop_orphan(qemu)?;
        }
        Ok(lock)
    }

    /// Stops a QEMU that lost its helper, if there is one. For the daemon, once a helper died.
    pub(crate) fn stop_orphan_of(path: &Path, qemu: &Path) -> io::Result<()> {
        let qemu = std::fs::canonicalize(qemu)?;
        let mut record = path.as_os_str().to_owned();
        record.push(".pid");
        let lock = Self {
            file: OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(path)?,
            record: PathBuf::from(record),
        };
        if lock.recorded_orphan(&qemu).is_some() {
            lock.stop_orphan(&qemu)?;
        }
        Ok(())
    }

    fn recorded_orphan(&self, qemu: &Path) -> Option<i32> {
        let recorded = std::fs::read_to_string(&self.record).ok()?;
        let pid: i32 = recorded.trim().parse().ok()?;
        let is_orphan = parent_of(pid) == Some(1);
        let is_ours = executable_of(pid).is_some_and(|path| path == qemu);
        (is_orphan && is_ours).then_some(pid)
    }

    fn try_lock(&self) -> io::Result<bool> {
        // SAFETY: the descriptor belongs to `self.file`, which stays open for the call.
        let result = unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
            Ok(false)
        } else {
            Err(error)
        }
    }

    /// Only a process that is ours, runs this QEMU and has lost its parent is stopped. Anything
    /// else holding the lock means a live helper owns the VM.
    fn stop_orphan(&self, qemu: &Path) -> io::Result<()> {
        let pid = self.recorded_orphan(qemu).ok_or_else(busy)?;
        tracing::warn!(pid, "stopping a QEMU left behind by an earlier helper");
        match kill(Pid::from_raw(pid), Signal::SIGKILL) {
            Ok(()) | Err(Errno::ESRCH) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Records which process keeps the lock from now on. Replaced in one step.
    pub(crate) fn record_owner(&self, pid: u32) -> io::Result<()> {
        let mut temporary = self.record.as_os_str().to_owned();
        temporary.push(".new");
        let temporary = PathBuf::from(temporary);
        std::fs::write(&temporary, pid.to_string())?;
        std::fs::rename(&temporary, &self.record)
    }

    /// A descriptor for QEMU to inherit; the lock stays held while either one is open.
    pub(crate) fn share(&self) -> io::Result<OwnedFd> {
        self.file.as_fd().try_clone_to_owned()
    }
}

fn busy() -> io::Error {
    io::Error::new(
        io::ErrorKind::ResourceBusy,
        "another VM is already running for this account",
    )
}

fn parent_of(pid: i32) -> Option<u32> {
    // SAFETY: proc_bsdinfo is plain data, for which all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = i32::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `info` is valid for writes of `size` bytes, as the call requires.
    let written =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (written == size).then_some(info.pbi_ppid)
}

fn executable_of(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let capacity = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is valid for writes of `capacity` bytes, as the call requires.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), capacity) };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    buffer.truncate(length);
    Some(PathBuf::from(OsStr::from_bytes(&buffer)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_held_lock_with_no_orphan_refuses_a_second_vm() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vm.lock");
        let qemu = Path::new("/usr/bin/false");
        let first = VmLock::acquire(&path, qemu).unwrap();
        first.record_owner(std::process::id()).unwrap();
        // A live process that is not an orphan keeps the lock.
        let error = VmLock::acquire(&path, qemu).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
    }

    #[test]
    fn the_lock_is_free_again_once_every_descriptor_is_closed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vm.lock");
        let qemu = Path::new("/usr/bin/false");
        let first = VmLock::acquire(&path, qemu).unwrap();
        let shared = first.share().unwrap();
        drop(first);
        // Only the shared descriptor is left, and it still holds the lock.
        assert!(VmLock::acquire(&path, qemu).is_err());
        drop(shared);
        // Another test starting a process holds a copy of every descriptor until its exec.
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Err(error) = VmLock::acquire(&path, qemu) {
            assert!(Instant::now() < deadline, "{error}");
            sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_process_that_is_not_our_qemu_is_never_stopped() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vm.lock");
        let held = VmLock::acquire(&path, Path::new("/usr/bin/false")).unwrap();
        held.record_owner(1).unwrap();
        // Parent of pid 1 is not 1, and its program is not the QEMU we ask about.
        let error = VmLock::acquire(&path, Path::new("/usr/bin/false"))
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
    }
}
