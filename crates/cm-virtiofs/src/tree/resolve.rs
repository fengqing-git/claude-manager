//! Getting from a node id to something the host can act on.
//!
//! A node's location is its parent and name. An fd comes from the node's pin, from the cache, or
//! by walking down again from the nearest ancestor that has one. Each step is one no-follow
//! `openat`, checked against the inode the node was first seen as.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, openat};
use nix::sys::stat::{FileStat, Mode, fstat, fstatat};

use super::attr::{self, Attr, Kind, OwnerOverride};
use super::share::ShareState;
use super::state::State;
use super::{FsResult, NodeId, ROOT_NODE, SharedTree};

/// `O_EVTONLY` does not keep a volume from unmounting. Alone it needs read permission.
fn event_only() -> OFlag {
    OFlag::from_bits_retain(libc::O_EVTONLY)
        | OFlag::O_NOFOLLOW
        | OFlag::O_CLOEXEC
        | OFlag::O_NONBLOCK
}

/// A directory one may only pass through (mode 0o100, say) still has to work as a `*at` base.
fn searchable_directory() -> OFlag {
    event_only() | OFlag::from_bits_retain(libc::O_SEARCH)
}

/// For a directory that can be listed but not searched.
fn readable_directory() -> OFlag {
    event_only() | OFlag::O_DIRECTORY
}

fn node_flags(kind: Kind) -> Result<OFlag, Errno> {
    match kind {
        Kind::Directory => Ok(searchable_directory()),
        Kind::Regular => Ok(event_only()),
        Kind::Symlink => Ok(OFlag::from_bits_retain(libc::O_EVTONLY)
            | OFlag::from_bits_retain(libc::O_SYMLINK)
            | OFlag::O_CLOEXEC
            | OFlag::O_NONBLOCK),
        Kind::Special => Err(Errno::ENXIO),
    }
}

/// Opens a directory with whichever of search or read permission it allows.
pub(super) fn open_directory_at(directory: &impl AsFd, name: &[u8]) -> FsResult<OwnedFd> {
    match openat(
        directory.as_fd(),
        name,
        searchable_directory(),
        Mode::empty(),
    ) {
        Err(Errno::EACCES) => openat(directory.as_fd(), name, readable_directory(), Mode::empty()),
        result => result,
    }
}

/// A location that no longer holds this node is stale rather than missing: the guest asked for
/// a node it knows about, and should look the name up again.
pub(super) fn stale_if_gone(error: Errno) -> Errno {
    match error {
        Errno::ENOENT | Errno::ENOTDIR | Errno::ELOOP => Errno::ESTALE,
        other => other,
    }
}

struct Step {
    id: NodeId,
    name: Box<[u8]>,
    dev: u64,
    ino: u64,
    kind: Kind,
}

enum FdPlan {
    Ready(Arc<OwnedFd>),
    Walk {
        base: Arc<OwnedFd>,
        steps: Vec<Step>,
    },
}

/// A location by name, for what may not or need not be opened.
pub(super) struct Location {
    pub(super) parent: Arc<OwnedFd>,
    pub(super) name: Box<[u8]>,
}

/// What metadata changes act on.
pub(super) enum Target {
    Fd(Arc<OwnedFd>),
    At(Location),
}

/// Facts about a node, copied out of the lock.
pub(super) struct NodeInfo {
    pub(super) share: Arc<ShareState>,
    pub(super) kind: Kind,
    pub(super) parent: NodeId,
    /// The directory holding `name` when that is not `parent`'s: see `NodeTable::foreign_root`.
    pub(super) base: Option<Arc<OwnedFd>>,
    pub(super) name: Box<[u8]>,
    pub(super) dev: u64,
    pub(super) ino: u64,
}

impl NodeInfo {
    pub(super) fn matches(&self, stat: &FileStat) -> bool {
        attr::device(stat) == self.dev && stat.st_ino == self.ino
    }
}

impl State {
    fn plan_fd(&mut self, id: NodeId) -> FsResult<FdPlan> {
        let mut steps = Vec::new();
        let mut current = id;
        let base = loop {
            let node = self.nodes.get(current).ok_or(Errno::ESTALE)?;
            if let Some(fd) = &node.pinned_fd {
                break fd.clone();
            }
            if let Some(fd) = self.cache.get(current) {
                break fd;
            }
            steps.push(Step {
                id: current,
                name: node.name.clone(),
                dev: node.dev,
                ino: node.ino,
                kind: node.kind,
            });
            if let Some(fd) = self.nodes.foreign_root(node) {
                break fd;
            }
            current = node.parent;
        };
        if steps.is_empty() {
            Ok(FdPlan::Ready(base))
        } else {
            Ok(FdPlan::Walk { base, steps })
        }
    }

    pub(super) fn node_info(&self, id: NodeId) -> FsResult<NodeInfo> {
        let node = self.nodes.get(id).ok_or(Errno::ESTALE)?;
        Ok(NodeInfo {
            share: node.share.clone(),
            kind: node.kind,
            parent: node.parent,
            base: self.nodes.foreign_root(node),
            name: node.name.clone(),
            dev: node.dev,
            ino: node.ino,
        })
    }

    pub(super) fn chown_of(&self, id: NodeId) -> FsResult<OwnerOverride> {
        Ok(self.nodes.get(id).ok_or(Errno::ESTALE)?.chown)
    }
}

impl SharedTree {
    /// An fd for the node, for use as a `*at` base or with `f*` calls. Not for special files.
    pub(super) fn node_fd(&self, id: NodeId) -> FsResult<Arc<OwnedFd>> {
        match self.with_state(|state| state.plan_fd(id))? {
            FdPlan::Ready(fd) => Ok(fd),
            FdPlan::Walk { base, steps } => self.walk_down(base, steps),
        }
    }

    /// The directory a node's name is in.
    pub(super) fn parent_fd(&self, info: &NodeInfo) -> FsResult<Arc<OwnedFd>> {
        match &info.base {
            Some(fd) => Ok(fd.clone()),
            None => self.node_fd(info.parent),
        }
    }

    fn walk_down(&self, mut base: Arc<OwnedFd>, steps: Vec<Step>) -> FsResult<Arc<OwnedFd>> {
        for step in steps.iter().rev() {
            let flags = node_flags(step.kind)?;
            let opened = match self.open_at_with_room(&base, &step.name, flags, Mode::empty()) {
                Err(Errno::EACCES) if step.kind == Kind::Directory => {
                    let flags = readable_directory();
                    self.open_at_with_room(&base, &step.name, flags, Mode::empty())
                }
                result => result,
            };
            let fd = opened.map_err(stale_if_gone)?;
            let stat = fstat(&fd)?;
            if attr::device(&stat) != step.dev || stat.st_ino != step.ino {
                return Err(Errno::ESTALE);
            }
            let fd = Arc::new(fd);
            self.with_state(|state| state.cache_fd(step.id, fd.clone()));
            base = fd;
        }
        Ok(base)
    }

    /// `openat` that makes room in the cache and retries once if the process is out of fds.
    pub(super) fn open_at_with_room(
        &self,
        directory: &impl AsFd,
        name: &[u8],
        flags: OFlag,
        mode: Mode,
    ) -> FsResult<OwnedFd> {
        match openat(directory.as_fd(), name, flags, mode) {
            Err(Errno::EMFILE | Errno::ENFILE) => {
                self.with_state(State::shed_fds);
                openat(directory.as_fd(), name, flags, mode)
            }
            result => result,
        }
    }

    /// A directory node and its fd. The virtual root has no fd, and is the caller's to handle.
    pub(super) fn directory(&self, id: NodeId) -> FsResult<(Arc<ShareState>, Arc<OwnedFd>)> {
        let (share, kind) = self.with_state(|state| {
            let node = state.nodes.get(id).ok_or(Errno::ESTALE)?;
            Ok::<_, Errno>((node.share.clone(), node.kind))
        })?;
        if kind != Kind::Directory {
            return Err(Errno::ENOTDIR);
        }
        Ok((share, self.node_fd(id)?))
    }

    /// A directory that entries may be created in or removed from.
    pub(super) fn writable_directory(
        &self,
        id: NodeId,
    ) -> FsResult<(Arc<ShareState>, Arc<OwnedFd>)> {
        if id == ROOT_NODE {
            return Err(Errno::EACCES);
        }
        let (share, fd) = self.directory(id)?;
        if share.read_only {
            return Err(Errno::EROFS);
        }
        Ok((share, fd))
    }

    /// Reads a node's attributes without opening anything new when the parent is at hand.
    pub(super) fn stat_node(&self, id: NodeId) -> FsResult<(FileStat, OwnerOverride)> {
        enum Source {
            Fd(Arc<OwnedFd>),
            At(NodeInfo),
        }
        let (source, chown) = self.with_state(|state| {
            let node = state.nodes.get(id).ok_or(Errno::ESTALE)?;
            let chown = node.chown;
            let fd = node.pinned_fd.clone();
            let fd = fd.or_else(|| state.cache.get(id));
            let source = match fd {
                Some(fd) => Source::Fd(fd),
                None => Source::At(state.node_info(id)?),
            };
            Ok::<_, Errno>((source, chown))
        })?;
        let stat = match source {
            Source::Fd(fd) => fstat(&fd)?,
            Source::At(info) => self.stat_at_location(&info)?,
        };
        Ok((stat, chown))
    }

    /// Reads attributes by name, and checks the name still holds this node.
    pub(super) fn stat_at_location(&self, info: &NodeInfo) -> FsResult<FileStat> {
        let parent = self.parent_fd(info)?;
        let stat =
            fstatat(&parent, &*info.name, AtFlags::AT_SYMLINK_NOFOLLOW).map_err(stale_if_gone)?;
        if !info.matches(&stat) {
            return Err(Errno::ESTALE);
        }
        Ok(stat)
    }

    /// What a metadata change acts on: an fd already open, or else the name. Going by name needs
    /// no permission on the file itself, so a file with mode 0 can still be given a new mode.
    pub(super) fn target(&self, id: NodeId) -> FsResult<Target> {
        let (fd, info) = self.with_state(|state| {
            let node = state.nodes.get(id).ok_or(Errno::ESTALE)?;
            let fd = node.pinned_fd.clone();
            let fd = fd.or_else(|| state.cache.get(id));
            Ok::<_, Errno>((fd, state.node_info(id)?))
        })?;
        if let Some(fd) = fd {
            return Ok(Target::Fd(fd));
        }
        self.stat_at_location(&info)?;
        let parent = self.parent_fd(&info)?;
        Ok(Target::At(Location {
            parent,
            name: info.name,
        }))
    }

    pub(super) fn attr_from(&self, stat: &FileStat, chown: OwnerOverride) -> Attr {
        Attr::from_stat(stat, self.owner, chown)
    }
}
