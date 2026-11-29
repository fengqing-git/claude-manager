//! Operations on names in a directory: finding, creating, linking, removing and renaming them.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, readlinkat, renameat};
use nix::sys::stat::{FileStat, Mode, fstat, fstatat, mkdirat};
use nix::unistd::{UnlinkatFlags, linkat, symlinkat, unlinkat};

use super::attr::{self, Attr, Kind};
use super::hidden::Change;
use super::name::Name;
use super::nodes::NewNode;
use super::resolve::stale_if_gone;
use super::share::ShareState;
use super::view_ops::is_record;
use super::{FsResult, NodeId, ROOT_NODE, SharedTree, sys};

/// A node the guest now holds one more lookup on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub(crate) node: NodeId,
    pub(crate) attr: Attr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenameMode {
    Replace,
    NoReplace,
    Exchange,
}

impl SharedTree {
    pub(crate) fn lookup(&self, parent: NodeId, name: Name<'_>) -> FsResult<Entry> {
        if parent == ROOT_NODE {
            return self.lookup_share(name);
        }
        if let Some(root) = self.view_root(parent) {
            return self.lookup_in_view(&root, parent, name);
        }
        let (share, directory) = self.directory(parent)?;
        let stat = fstatat(&directory, name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW)?;
        self.register(&share, parent, name.as_bytes(), &stat)
    }

    fn lookup_share(&self, name: Name<'_>) -> FsResult<Entry> {
        let key = std::str::from_utf8(name.as_bytes()).map_err(|_| Errno::ENOENT)?;
        let share = self
            .with_state(|state| state.shares.get(key).cloned())
            .ok_or(Errno::ENOENT)?;
        self.register_share_root(&share)
    }

    pub(super) fn register_share_root(&self, share: &Arc<ShareState>) -> FsResult<Entry> {
        let stat = fstat(&share.root_fd)?;
        let (node, chown) = self.with_state(|state| {
            // Checked here, under the lock: `replace` may have withdrawn the share since the
            // caller looked it up, and a node added now would bring it back.
            let is_current = state
                .shares
                .get(&share.key)
                .is_some_and(|current| current.id == share.id);
            if !is_current {
                return Err(Errno::ENOENT);
            }
            let node = state
                .nodes
                .upsert_share_root(share, share.root_dev, share.root_ino)?;
            Ok::<_, Errno>((node, state.chown_of(node)?))
        })?;
        Ok(Entry {
            node,
            attr: self.attr_from(&stat, chown),
        })
    }

    /// Counts one lookup on the inode's node, and notes this name as where it was last seen.
    pub(super) fn register(
        &self,
        share: &Arc<ShareState>,
        parent: NodeId,
        name: &[u8],
        stat: &FileStat,
    ) -> FsResult<Entry> {
        let found = (attr::device(stat), stat.st_ino);
        let (node, chown) = self.with_state(|state| {
            if !state.may_register(share, parent, name)
                || state.is_hidden(share, parent, name, Some(found))
            {
                return Err(Errno::ENOENT);
            }
            let node = state.nodes.upsert(NewNode {
                share,
                dev: attr::device(stat),
                ino: stat.st_ino,
                kind: Kind::of(stat),
                parent,
                name,
            })?;
            Ok::<_, Errno>((node, state.chown_of(node)?))
        })?;
        Ok(Entry {
            node,
            attr: self.attr_from(stat, chown),
        })
    }

    pub(crate) fn forget(&self, node: NodeId, count: u64) {
        self.with_state(|state| state.nodes.forget(node, count));
    }

    pub(crate) fn read_link(&self, node: NodeId) -> FsResult<Vec<u8>> {
        if node == ROOT_NODE {
            return Err(Errno::EINVAL);
        }
        let info = self.with_state(|state| state.node_info(node))?;
        if info.kind != Kind::Symlink {
            return Err(Errno::EINVAL);
        }
        let parent = self.parent_fd(&info)?;
        self.stat_at_location(&info)?;
        let target = readlinkat(&parent, &*info.name).map_err(stale_if_gone)?;
        Ok(std::os::unix::ffi::OsStringExt::into_vec(target))
    }

    pub(crate) fn make_symlink(
        &self,
        parent: NodeId,
        name: Name<'_>,
        target: &[u8],
    ) -> FsResult<Entry> {
        let (share, directory) = self.directory_for_new(parent, name)?;
        symlinkat(target, &directory, name.as_bytes())?;
        self.register_new(&share, parent, name, &directory)
    }

    pub(crate) fn make_directory(
        &self,
        parent: NodeId,
        name: Name<'_>,
        mode: u32,
        umask: u32,
    ) -> FsResult<Entry> {
        let (share, directory) = self.writable_directory(parent)?;
        self.refuse_hidden(&share, &directory, parent, name, Change::MakeDirectory)?;
        let mode = attr::settable_mode(mode & !umask, true);
        let mode = Mode::from_bits_truncate(mode as libc::mode_t);
        if let Some(root) = self.view_root(parent) {
            return self.make_directory_in_view(&root, parent, name, mode);
        }
        mkdirat(&directory, name.as_bytes(), mode)?;
        self.register_new(&share, parent, name, &directory)
    }

    /// Only regular files and FIFOs: the guest has no business making devices on the Mac.
    pub(crate) fn make_node(
        &self,
        parent: NodeId,
        name: Name<'_>,
        mode: u32,
        umask: u32,
    ) -> FsResult<Entry> {
        let (share, directory) = self.directory_for_new(parent, name)?;
        let format = mode & u32::from(libc::S_IFMT);
        let permissions = attr::settable_mode(mode & !umask, false) as libc::mode_t;
        let is_regular = format == 0 || format == u32::from(libc::S_IFREG);
        let origin = is_regular
            .then(|| self.pending_origin(parent, name))
            .flatten();
        if is_regular {
            let flags = OFlag::O_CREAT
                | OFlag::O_EXCL
                | OFlag::O_WRONLY
                | OFlag::O_NOFOLLOW
                | OFlag::O_CLOEXEC
                | OFlag::O_NONBLOCK;
            self.open_at_with_room(
                &directory,
                name.as_bytes(),
                flags,
                Mode::from_bits_truncate(permissions),
            )?;
        } else if format == u32::from(libc::S_IFIFO) {
            let c_name = name.to_c_string()?;
            sys::make_fifo(directory.as_fd(), &c_name, permissions)?;
        } else if format == u32::from(libc::S_IFSOCK) {
            // Only the node: whoever bound it inside Linux keeps the connection to itself.
            let c_name = name.to_c_string()?;
            sys::make_socket_node(directory.as_fd(), &c_name, permissions)?;
        } else {
            return Err(Errno::EPERM);
        }
        let entry = self.register_new(&share, parent, name, &directory)?;
        if let Some(origin) = origin {
            origin.record();
        }
        Ok(entry)
    }

    /// Registers what was just created. If the table is full the entry is removed again, because
    /// the guest is about to be told the creation failed.
    pub(super) fn register_new(
        &self,
        share: &Arc<ShareState>,
        parent: NodeId,
        name: Name<'_>,
        directory: &Arc<OwnedFd>,
    ) -> FsResult<Entry> {
        let stat = fstatat(directory, name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW)?;
        let registered = self.register(share, parent, name.as_bytes(), &stat);
        if registered.is_err() {
            let flag = if Kind::of(&stat) == Kind::Directory {
                UnlinkatFlags::RemoveDir
            } else {
                UnlinkatFlags::NoRemoveDir
            };
            // Best effort: the original error is the one that matters.
            let _ = unlinkat(directory, name.as_bytes(), flag);
        }
        registered
    }

    pub(crate) fn unlink(&self, parent: NodeId, name: Name<'_>) -> FsResult<()> {
        let (share, directory) = self.directory_for_removal(parent, name)?;
        if share.library_view().is_some() && is_record(name) {
            return Err(Errno::EPERM);
        }
        unlinkat(&directory, name.as_bytes(), UnlinkatFlags::NoRemoveDir)
    }

    pub(crate) fn remove_directory(&self, parent: NodeId, name: Name<'_>) -> FsResult<()> {
        let (_, directory) = self.directory_for_removal(parent, name)?;
        unlinkat(&directory, name.as_bytes(), UnlinkatFlags::RemoveDir)
    }

    pub(crate) fn rename(
        &self,
        old_parent: NodeId,
        old_name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        mode: RenameMode,
    ) -> FsResult<()> {
        let (old_share, old_directory) = self.directory_for_rename(old_parent, old_name)?;
        let (new_share, new_directory) = self.directory_for_rename(new_parent, new_name)?;
        if old_share.id != new_share.id {
            return Err(Errno::EXDEV);
        }
        // A record in the library may be neither moved away nor replaced.
        if old_share.library_view().is_some() && (is_record(old_name) || is_record(new_name)) {
            return Err(Errno::EPERM);
        }
        match mode {
            RenameMode::Replace => renameat(
                &old_directory,
                old_name.as_bytes(),
                &new_directory,
                new_name.as_bytes(),
            )?,
            RenameMode::NoReplace | RenameMode::Exchange => {
                let flags = if mode == RenameMode::Exchange {
                    libc::RENAME_SWAP
                } else {
                    libc::RENAME_EXCL
                };
                sys::rename_with_flags(
                    old_directory.as_fd(),
                    &old_name.to_c_string()?,
                    new_directory.as_fd(),
                    &new_name.to_c_string()?,
                    flags,
                )?;
            }
        }
        self.note_moved(&new_share, &new_directory, new_parent, new_name);
        if mode == RenameMode::Exchange {
            self.note_moved(&old_share, &old_directory, old_parent, old_name);
        }
        Ok(())
    }

    /// Updates the node at a name that just changed hands. If this fails the node's location is
    /// merely stale, which the next use reports and the next lookup repairs.
    fn note_moved(
        &self,
        share: &Arc<ShareState>,
        directory: &Arc<OwnedFd>,
        parent: NodeId,
        name: Name<'_>,
    ) {
        if let Ok(stat) = fstatat(directory, name.as_bytes(), AtFlags::AT_SYMLINK_NOFOLLOW) {
            let key = (share.id, attr::device(&stat), stat.st_ino);
            self.with_state(|state| state.nodes.relocate_inode(key, parent, name.as_bytes()));
        }
    }

    pub(crate) fn link(
        &self,
        node: NodeId,
        new_parent: NodeId,
        new_name: Name<'_>,
    ) -> FsResult<Entry> {
        if node == ROOT_NODE {
            return Err(Errno::EPERM);
        }
        let (share, new_directory) = self.directory_for_new(new_parent, new_name)?;
        let info = self.with_state(|state| state.node_info(node))?;
        if info.share.id != share.id {
            return Err(Errno::EXDEV);
        }
        if info.kind == Kind::Directory {
            return Err(Errno::EPERM);
        }
        let source_directory = self.parent_fd(&info)?;
        linkat(
            &source_directory,
            &*info.name,
            &new_directory,
            new_name.as_bytes(),
            AtFlags::empty(),
        )
        .map_err(stale_if_gone)?;
        // The source name may have been swapped for another file in the meantime. The link must
        // not expose a file the guest did not name.
        let stat = fstatat(
            &new_directory,
            new_name.as_bytes(),
            AtFlags::AT_SYMLINK_NOFOLLOW,
        )?;
        if !info.matches(&stat) {
            unlinkat(
                &new_directory,
                new_name.as_bytes(),
                UnlinkatFlags::NoRemoveDir,
            )?;
            return Err(Errno::ESTALE);
        }
        self.register_new(&share, new_parent, new_name, &new_directory)
    }
}
