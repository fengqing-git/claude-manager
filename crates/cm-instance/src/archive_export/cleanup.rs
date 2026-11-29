use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::error::{InstanceError, Result};

pub(crate) struct Worker {
    directory: Option<Directory>,
    identity: (u64, u64),
    guard: Option<File>,
}

enum Directory {
    Temporary(TempDir),
    #[cfg(windows)]
    Private(PathBuf),
}

impl Directory {
    fn path(&self) -> &Path {
        match self {
            Self::Temporary(directory) => directory.path(),
            #[cfg(windows)]
            Self::Private(path) => path,
        }
    }

    fn keep(self) -> std::path::PathBuf {
        match self {
            Self::Temporary(directory) => directory.keep(),
            #[cfg(windows)]
            Self::Private(path) => path,
        }
    }
}

impl Worker {
    pub(crate) fn new(directory: TempDir) -> Result<Self> {
        Self::at(Directory::Temporary(directory))
    }

    #[cfg(windows)]
    pub(crate) fn create_private(path: &Path) -> Result<Self> {
        cm_platform::create_private_dir_new(path).map_err(|error| {
            InstanceError::io("creating the private VM worker")(io::Error::other(error))
        })?;
        let worker = Self::at(Directory::Private(path.to_owned()));
        if worker.is_err() {
            let _ = fs::remove_dir(path);
        }
        worker
    }

    fn at(directory: Directory) -> Result<Self> {
        let guard = open_directory(directory.path())
            .map_err(InstanceError::io("checking the private export worker"))?;
        let identity = cm_platform::file_identity(&guard).map_err(InstanceError::io(
            "checking the private export worker identity",
        ))?;
        Ok(Self {
            directory: Some(directory),
            identity,
            guard: Some(guard),
        })
    }

    pub(crate) async fn remove(&mut self) -> Result<()> {
        let Some(directory) = self.directory.take() else {
            return Ok(());
        };
        let path = directory.keep();
        let expected = self.identity;
        let guard = self.guard.take();
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            remove(&path, expected, Duration::from_secs(10))
        })
        .await
        .map_err(InstanceError::join("cleaning up the private export worker"))?
        .map_err(InstanceError::io("cleaning up the private export worker"))
    }
}

#[cfg(windows)]
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(Directory::Private(path)) = self.directory.take() {
            let _guard = self.guard.take();
            if let Err(error) = remove(&path, self.identity, Duration::ZERO) {
                tracing::warn!(%error, "cannot remove the private VM worker");
            }
        }
    }
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    cm_platform::file_identity(&open_directory(path)?)
}

fn open_directory(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000 | 0x02000000);
    }
    let file: File = options.open(path)?;
    let metadata = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
    }
    if !metadata.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    Ok(file)
}

fn remove(path: &Path, expected: (u64, u64), timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        match identity(path) {
            Ok(actual) if actual != expected => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "private export worker directory was replaced",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) if Instant::now() < deadline && retryable(&error) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error),
        }
    }
}

fn retryable(error: &io::Error) -> bool {
    #[cfg(windows)]
    if error.raw_os_error() == Some(32) {
        return true;
    }
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::WouldBlock
            | io::ErrorKind::DirectoryNotEmpty
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_refuses_a_replaced_directory() {
        let parent = tempfile::tempdir().unwrap();
        let path = parent.path().join("worker");
        fs::create_dir(&path).unwrap();
        let expected = identity(&path).unwrap();
        fs::rename(&path, parent.path().join("original")).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("sentinel"), b"preserve").unwrap();
        assert!(remove(&path, expected, Duration::ZERO).is_err());
        assert_eq!(fs::read(path.join("sentinel")).unwrap(), b"preserve");
        assert!(parent.path().join("original").is_dir());
    }

    #[tokio::test]
    async fn cleanup_removes_only_the_owned_worker() {
        let parent = tempfile::tempdir().unwrap();
        let directory = tempfile::tempdir_in(parent.path()).unwrap();
        let path = directory.path().to_owned();
        fs::write(path.join("owned"), b"temporary").unwrap();
        let sentinel = parent.path().join("sentinel");
        fs::write(&sentinel, b"preserve").unwrap();
        let mut worker = Worker::new(directory).unwrap();
        worker.remove().await.unwrap();
        worker.remove().await.unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(sentinel).unwrap(), b"preserve");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn cleanup_waits_for_a_released_windows_handle() {
        use std::os::windows::fs::OpenOptionsExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_owned();
        let file = path.join("locked");
        fs::write(&file, b"temporary").unwrap();
        let handle = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(file)
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(handle);
        });
        let mut worker = Worker::new(directory).unwrap();
        worker.remove().await.unwrap();
        release.join().unwrap();
        assert!(!path.exists());
    }
}
