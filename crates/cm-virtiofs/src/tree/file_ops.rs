//! Open files: opening, creating and the calls that take a file handle.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use nix::errno::Errno;
use nix::fcntl::OFlag;
use nix::sys::stat::{FileStat, Mode, fstat};
use nix::unistd::{Whence, fsync, ftruncate, lseek};

use super::attr::{self, Kind};
use super::entry_ops::Entry;
use super::handles::HandleKind;
use super::name::Name;
use super::resolve::stale_if_gone;
use super::share::ShareState;
use super::state::OpenFile;
use super::{FsResult, NodeId, ROOT_NODE, SharedTree, sys};

/// Flags every opened file gets: never follow a symlink, never block on a swapped-in FIFO.
fn open_guard() -> OFlag {
    OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK
}

fn is_write_access(flags: OFlag) -> bool {
    flags.intersects(OFlag::O_WRONLY | OFlag::O_RDWR | OFlag::O_TRUNC)
}

fn file_handle(fd: &Arc<OwnedFd>, flags: OFlag) -> HandleKind {
    HandleKind::File {
        fd: fd.clone(),
        is_writable: flags.intersects(OFlag::O_WRONLY | OFlag::O_RDWR),
        is_append: flags.contains(OFlag::O_APPEND),
    }
}

fn require_regular(stat: &FileStat) -> FsResult<()> {
    match Kind::of(stat) {
        Kind::Regular => Ok(()),
        Kind::Directory => Err(Errno::EISDIR),
        Kind::Symlink => Err(Errno::ELOOP),
        Kind::Special => Err(Errno::ENXIO),
    }
}

impl SharedTree {
    /// `flags` holds host open flags. Create flags have no place here, and are dropped.
    pub(crate) fn open(&self, node: NodeId, flags: OFlag) -> FsResult<u64> {
        if node == ROOT_NODE {
            return Err(Errno::EISDIR);
        }
        let info = self.with_state(|state| state.node_info(node))?;
        match info.kind {
            Kind::Regular => {}
            Kind::Directory => return Err(Errno::EISDIR),
            Kind::Symlink => return Err(Errno::ELOOP),
            Kind::Special => return Err(Errno::ENXIO),
        }
        let flags = flags & !(OFlag::O_CREAT | OFlag::O_EXCL);
        if is_write_access(flags) && info.share.read_only {
            return Err(Errno::EROFS);
        }
        self.require_handle_room(1)?;
        let parent = self.parent_fd(&info)?;
        // Truncating waits until the file has been identified: the name may hold another file.
        let open_flags = (flags & !OFlag::O_TRUNC) | open_guard();
        let fd = self
            .open_at_with_room(&parent, &info.name, open_flags, Mode::empty())
            .map_err(stale_if_gone)?;
        let stat = fstat(&fd)?;
        if !info.matches(&stat) || Kind::of(&stat) != Kind::Regular {
            return Err(Errno::ESTALE);
        }
        if flags.contains(OFlag::O_TRUNC) {
            ftruncate(&fd, 0)?;
        }
        let fd = Arc::new(fd);
        let kind = file_handle(&fd, flags);
        self.add_handle(node, Some(info.share.clone()), kind, 1, Some(fd))
    }

    pub(crate) fn create(
        &self,
        parent: NodeId,
        name: Name<'_>,
        flags: OFlag,
        mode: u32,
        umask: u32,
    ) -> FsResult<(Entry, u64)> {
        let (share, directory) = self.directory_for_new(parent, name)?;
        self.require_handle_room(1)?;
        let permissions = attr::settable_mode(mode & !umask, false) as libc::mode_t;
        let permissions = Mode::from_bits_truncate(permissions);
        let open_flags = flags | OFlag::O_CREAT | open_guard();
        let origin = self.pending_origin(parent, name);
        // A conversation's origin is recorded only when this call is what made its file.
        let (fd, is_new) = if origin.is_some() && !flags.contains(OFlag::O_EXCL) {
            let exclusive = open_flags | OFlag::O_EXCL;
            match self.open_at_with_room(&directory, name.as_bytes(), exclusive, permissions) {
                Ok(fd) => (fd, true),
                Err(Errno::EEXIST) => (
                    self.open_at_with_room(&directory, name.as_bytes(), open_flags, permissions)?,
                    false,
                ),
                Err(error) => return Err(error),
            }
        } else {
            let fd =
                self.open_at_with_room(&directory, name.as_bytes(), open_flags, permissions)?;
            (fd, flags.contains(OFlag::O_EXCL))
        };
        let stat = fstat(&fd)?;
        require_regular(&stat)?;
        if let Some(origin) = origin.filter(|_| is_new) {
            origin.record();
        }
        // Not rolled back on failure: without O_EXCL this may be a file that was already there.
        let entry = self.register(&share, parent, name.as_bytes(), &stat)?;
        let fd = Arc::new(fd);
        let kind = file_handle(&fd, flags);
        let fh = self.add_handle(entry.node, Some(share.clone()), kind, 1, Some(fd));
        match fh {
            Ok(fh) => Ok((entry, fh)),
            Err(error) => {
                self.forget(entry.node, 1);
                Err(error)
            }
        }
    }

    /// Refuses early what `add_handle` would refuse, before anything is opened for it.
    pub(super) fn require_handle_room(&self, fds: usize) -> FsResult<()> {
        if self.with_state(|state| state.check_handle_room(fds)) {
            Ok(())
        } else {
            Err(Errno::EMFILE)
        }
    }

    pub(super) fn add_handle(
        &self,
        node: NodeId,
        share: Option<Arc<ShareState>>,
        kind: HandleKind,
        fds: usize,
        pin: Option<Arc<OwnedFd>>,
    ) -> FsResult<u64> {
        self.with_state(|state| state.add_handle(node, share, kind, fds, pin))
    }

    pub(crate) fn file_for_read(&self, node: NodeId, fh: u64) -> FsResult<Arc<OwnedFd>> {
        Ok(self.with_state(|state| state.file(node, fh))?.fd)
    }

    pub(crate) fn file_for_write(&self, node: NodeId, fh: u64) -> FsResult<Arc<OwnedFd>> {
        Ok(self.writable_file(node, fh)?.fd)
    }

    /// The fd and offset for a WRITE. `pwrite` on macOS writes at the offset it is given even on
    /// an `O_APPEND` fd, where Linux would append, so appending goes to the end of the file by
    /// hand. A writer on the Mac could still get in between; the guest's own writes to a file
    /// come one at a time.
    pub(crate) fn write_position(
        &self,
        node: NodeId,
        fh: u64,
        offset: u64,
    ) -> FsResult<(Arc<OwnedFd>, u64)> {
        let file = self.writable_file(node, fh)?;
        let offset = if file.is_append {
            fstat(&file.fd)?.st_size as u64
        } else {
            offset
        };
        Ok((file.fd, offset))
    }

    fn writable_file(&self, node: NodeId, fh: u64) -> FsResult<OpenFile> {
        let file = self.with_state(|state| state.file(node, fh))?;
        if file.share.read_only {
            return Err(Errno::EROFS);
        }
        if !file.is_writable {
            return Err(Errno::EBADF);
        }
        Ok(file)
    }

    pub(crate) fn flush(&self, node: NodeId, fh: u64) -> FsResult<()> {
        self.with_state(|state| state.file(node, fh)).map(drop)
    }

    pub(crate) fn release(&self, fh: u64) -> FsResult<()> {
        self.with_state(|state| state.release(fh, false))
    }

    pub(crate) fn sync_file(&self, node: NodeId, fh: u64) -> FsResult<()> {
        fsync(self.file_for_read(node, fh)?)
    }

    /// Allocates and extends like Linux's mode 0. macOS can only preallocate past the end of a
    /// file, which is where the guest cannot otherwise count on space being there.
    pub(crate) fn allocate(&self, node: NodeId, fh: u64, offset: u64, length: u64) -> FsResult<()> {
        let fd = self.file_for_write(node, fh)?;
        let end = offset.checked_add(length).ok_or(Errno::EFBIG)?;
        let end = i64::try_from(end).map_err(|_| Errno::EFBIG)?;
        if length == 0 {
            return Err(Errno::EINVAL);
        }
        let size = fstat(&fd)?.st_size;
        if end <= size {
            return Ok(());
        }
        match sys::preallocate(fd.as_fd(), end - size) {
            Ok(()) | Err(Errno::ENOTSUP | Errno::EINVAL) => {}
            Err(error) => return Err(error),
        }
        ftruncate(&fd, end)
    }

    pub(crate) fn seek(&self, node: NodeId, fh: u64, offset: u64, whence: Whence) -> FsResult<u64> {
        let fd = self.file_for_read(node, fh)?;
        let offset = i64::try_from(offset).map_err(|_| Errno::EINVAL)?;
        Ok(lseek(&fd, offset, whence)? as u64)
    }
}
