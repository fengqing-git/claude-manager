//! A client's `wl_shm` pool, mapped read-only into this process.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Mutex;

use memmap2::{Mmap, MmapOptions};

/// Pools larger than this are refused; a 16K × 16K buffer is 1 GiB.
pub(crate) const MAX_POOL_BYTES: usize = 1 << 30;

#[derive(Debug)]
pub(crate) struct Pool {
    inner: Mutex<Mapping>,
}

#[derive(Debug)]
struct Mapping {
    fd: OwnedFd,
    map: Mmap,
}

impl Pool {
    pub fn new(fd: OwnedFd, size: usize) -> io::Result<Self> {
        let map = map(&fd, size)?;
        Ok(Self {
            inner: Mutex::new(Mapping { fd, map }),
        })
    }

    pub fn size(&self) -> usize {
        self.inner.lock().map(|inner| inner.map.len()).unwrap_or(0)
    }

    /// Pools only grow.
    pub fn resize(&self, size: usize) -> io::Result<()> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("pool lock poisoned"))?;
        if size < inner.map.len() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        inner.map = map(&inner.fd, size)?;
        Ok(())
    }

    /// Runs `read` on the pool's bytes, unless the file behind it shrank below the mapping
    /// (reading past its end would raise SIGBUS).
    pub fn read<R>(&self, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let inner = self.inner.lock().ok()?;
        let stat = rustix::fs::fstat(inner.fd.as_fd()).ok()?;
        if usize::try_from(stat.st_size).ok()? < inner.map.len() {
            return None;
        }
        Some(read(&inner.map))
    }
}

fn map(fd: &OwnedFd, size: usize) -> io::Result<Mmap> {
    if size == 0 || size > MAX_POOL_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    // SAFETY: the mapping is read-only and private to this pool. The client may write to the
    // shared memory while it is mapped (it only tears the pixels of its own frame), and
    // `Pool::read` checks the file still covers the mapping before every read, so a client
    // that truncates its file is refused instead of faulting this process.
    unsafe { MmapOptions::new().len(size).map(fd) }
}
