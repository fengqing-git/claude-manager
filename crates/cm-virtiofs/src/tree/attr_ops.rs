//! Reading and changing attributes.

use std::os::fd::OwnedFd;

use nix::errno::Errno;
use nix::fcntl::OFlag;
use nix::sys::stat::{
    FchmodatFlags, Mode, UtimensatFlags, fchmod, fchmodat, fstat, futimens, utimensat,
};
use nix::sys::statfs::fstatfs;
use nix::sys::time::TimeSpec;
use nix::unistd::ftruncate;

use super::attr::{self, Attr, Kind};
use super::resolve::{Target, stale_if_gone};
use super::{FsResult, NodeId, ROOT_NODE, SharedTree};

const VIRTUAL_ROOT_INO: u64 = 1;
const VIRTUAL_BLOCK_SIZE: u32 = 4096;
const MAX_NAME_LENGTH: u32 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeChange {
    Now,
    At { seconds: i64, nanos: u32 },
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SetAttr {
    pub(crate) mode: Option<u32>,
    pub(crate) uid: Option<u32>,
    pub(crate) gid: Option<u32>,
    pub(crate) size: Option<u64>,
    pub(crate) atime: Option<TimeChange>,
    pub(crate) mtime: Option<TimeChange>,
    pub(crate) fh: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FsStats {
    pub(crate) blocks: u64,
    pub(crate) blocks_free: u64,
    pub(crate) blocks_available: u64,
    pub(crate) files: u64,
    pub(crate) files_free: u64,
    pub(crate) block_size: u32,
    pub(crate) name_length: u32,
}

impl SharedTree {
    pub(crate) fn get_attr(&self, node: NodeId, fh: Option<u64>) -> FsResult<Attr> {
        if node == ROOT_NODE {
            return Ok(self.root_attr());
        }
        if let Some(fh) = fh {
            let (file, chown) = self.with_state(|state| {
                Ok::<_, Errno>((state.file(node, fh)?, state.chown_of(node)?))
            })?;
            return Ok(self.attr_from(&fstat(&file.fd)?, chown));
        }
        let (stat, chown) = self.stat_node(node)?;
        Ok(self.attr_from(&stat, chown))
    }

    fn root_attr(&self) -> Attr {
        Attr {
            ino: VIRTUAL_ROOT_INO,
            size: 0,
            blocks: 0,
            atime: 0,
            mtime: 0,
            ctime: 0,
            atime_nanos: 0,
            mtime_nanos: 0,
            ctime_nanos: 0,
            mode: u32::from(libc::S_IFDIR) | 0o555,
            nlink: 2,
            uid: self.owner.uid,
            gid: self.owner.gid,
            block_size: VIRTUAL_BLOCK_SIZE,
        }
    }

    pub(crate) fn set_attr(&self, node: NodeId, change: &SetAttr) -> FsResult<Attr> {
        if node == ROOT_NODE {
            return Err(Errno::EROFS);
        }
        let info = self.with_state(|state| state.node_info(node))?;
        if info.share.read_only {
            return Err(Errno::EROFS);
        }
        if let Some(mode) = change.mode {
            let mode = attr::settable_mode(mode, info.kind == Kind::Directory) as libc::mode_t;
            self.apply_mode(node, Mode::from_bits_truncate(mode))?;
        }
        if let Some(size) = change.size {
            self.apply_size(node, size, change.fh)?;
        }
        if change.atime.is_some() || change.mtime.is_some() {
            self.apply_times(node, change.atime, change.mtime)?;
        }
        // The Mac's file keeps its owner; the guest's chown lives only on the node.
        if change.uid.is_some() || change.gid.is_some() {
            self.with_state(|state| {
                let node = state.nodes.get_mut(node).ok_or(Errno::ESTALE)?;
                node.chown.uid = change.uid.or(node.chown.uid);
                node.chown.gid = change.gid.or(node.chown.gid);
                Ok::<_, Errno>(())
            })?;
        }
        self.get_attr(node, None)
    }

    fn apply_mode(&self, node: NodeId, mode: Mode) -> FsResult<()> {
        match self.target(node)? {
            Target::Fd(fd) => fchmod(&fd, mode),
            Target::At(location) => fchmodat(
                &location.parent,
                &*location.name,
                mode,
                FchmodatFlags::NoFollowSymlink,
            )
            .map_err(stale_if_gone),
        }
    }

    fn apply_size(&self, node: NodeId, size: u64, fh: Option<u64>) -> FsResult<()> {
        let size = i64::try_from(size).map_err(|_| Errno::EFBIG)?;
        if let Some(fh) = fh {
            return ftruncate(self.file_for_write(node, fh)?, size);
        }
        ftruncate(self.open_for_truncate(node)?, size)
    }

    fn open_for_truncate(&self, node: NodeId) -> FsResult<OwnedFd> {
        let info = self.with_state(|state| state.node_info(node))?;
        match info.kind {
            Kind::Regular => {}
            Kind::Directory => return Err(Errno::EISDIR),
            Kind::Symlink | Kind::Special => return Err(Errno::EINVAL),
        }
        let parent = self.parent_fd(&info)?;
        let flags = OFlag::O_WRONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let fd = self
            .open_at_with_room(&parent, &info.name, flags, Mode::empty())
            .map_err(stale_if_gone)?;
        let stat = fstat(&fd)?;
        if !info.matches(&stat) || Kind::of(&stat) != Kind::Regular {
            return Err(Errno::ESTALE);
        }
        Ok(fd)
    }

    fn apply_times(
        &self,
        node: NodeId,
        atime: Option<TimeChange>,
        mtime: Option<TimeChange>,
    ) -> FsResult<()> {
        let atime = time_spec(atime)?;
        let mtime = time_spec(mtime)?;
        match self.target(node)? {
            Target::Fd(fd) => futimens(&fd, &atime, &mtime),
            Target::At(location) => utimensat(
                &location.parent,
                &*location.name,
                &atime,
                &mtime,
                UtimensatFlags::NoFollowSymlink,
            )
            .map_err(stale_if_gone),
        }
    }

    pub(crate) fn file_system_stats(&self, node: NodeId) -> FsResult<FsStats> {
        if node == ROOT_NODE {
            return Ok(FsStats {
                block_size: VIRTUAL_BLOCK_SIZE,
                name_length: MAX_NAME_LENGTH,
                ..FsStats::default()
            });
        }
        // Asks the share's root fd, which is always open and never needs a walk.
        let share = self.with_state(|state| state.node_info(node))?.share;
        let stats = fstatfs(&share.root_fd)?;
        Ok(FsStats {
            blocks: stats.blocks(),
            blocks_free: stats.blocks_free(),
            blocks_available: stats.blocks_available(),
            files: stats.files(),
            files_free: stats.files_free(),
            block_size: stats.block_size(),
            name_length: MAX_NAME_LENGTH,
        })
    }

    /// The guest kernel does its own permission checks (virtio-fs mounts `default_permissions`),
    /// so this only reports what the guest's view cannot: that the node is gone or read-only.
    pub(crate) fn check_access(&self, node: NodeId, mask: u32) -> FsResult<()> {
        const ALL: u32 = (libc::R_OK | libc::W_OK | libc::X_OK) as u32;
        if mask & !ALL != 0 {
            return Err(Errno::EINVAL);
        }
        let is_write_wanted = mask & libc::W_OK as u32 != 0;
        if node == ROOT_NODE {
            return if is_write_wanted {
                Err(Errno::EROFS)
            } else {
                Ok(())
            };
        }
        let info = self.with_state(|state| state.node_info(node))?;
        self.stat_node(node)?;
        if is_write_wanted && info.share.read_only {
            return Err(Errno::EROFS);
        }
        Ok(())
    }
}

fn time_spec(change: Option<TimeChange>) -> FsResult<TimeSpec> {
    match change {
        None => Ok(TimeSpec::UTIME_OMIT),
        Some(TimeChange::Now) => Ok(TimeSpec::UTIME_NOW),
        Some(TimeChange::At { seconds, nanos }) => {
            if nanos >= 1_000_000_000 {
                return Err(Errno::EINVAL);
            }
            Ok(TimeSpec::new(seconds, i64::from(nanos)))
        }
    }
}
