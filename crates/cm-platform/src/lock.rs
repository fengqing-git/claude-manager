use std::fs::{File, OpenOptions, TryLockError};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Held by the one process allowed to run; released when dropped or when the process exits,
/// even if it crashes.
#[derive(Debug)]
pub struct SingleInstanceLock {
    _file: File,
}

impl SingleInstanceLock {
    /// Takes the lock, or returns `None` when another process holds it.
    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options.open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holder_at_a_time() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon.lock");
        let first = SingleInstanceLock::try_acquire(&path).unwrap();
        assert!(first.is_some());
        assert!(SingleInstanceLock::try_acquire(&path).unwrap().is_none());
        drop(first);
        // A child that another test is spawning at this moment may briefly hold a copy of
        // the descriptor, and with it the lock, until it execs.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while SingleInstanceLock::try_acquire(&path).unwrap().is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "the lock was released"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
