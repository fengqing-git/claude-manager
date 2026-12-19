//! Open files and directories, by the `fh` handed to the guest.

use std::collections::{HashMap, HashSet};
use std::os::fd::OwnedFd;
use std::sync::Arc;

use parking_lot::Mutex;

use super::NodeId;
use super::dir::DirCursor;
use super::share::ShareState;

pub(super) enum HandleKind {
    File {
        fd: Arc<OwnedFd>,
        is_writable: bool,
        is_append: bool,
    },
    Directory(Arc<Mutex<DirCursor>>),
}

pub(super) struct Handle {
    pub(super) node: NodeId,
    /// `None` only for a directory handle on the virtual root.
    pub(super) share: Option<Arc<ShareState>>,
    pub(super) kind: HandleKind,
    /// How many descriptors `kind` holds of its own.
    pub(super) fds: usize,
}

impl Handle {
    /// The descriptor the handle's node may be pinned with.
    pub(super) fn own_fd(&self) -> Option<&Arc<OwnedFd>> {
        match &self.kind {
            HandleKind::File { fd, .. } => Some(fd),
            HandleKind::Directory(_) => None,
        }
    }
}

pub(super) struct Handles {
    limit: usize,
    next_fh: u64,
    open: HashMap<u64, Handle>,
    /// The sum of the open handles' `fds`.
    fds: usize,
}

impl Handles {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            next_fh: 1,
            open: HashMap::new(),
            fds: 0,
        }
    }

    pub(super) fn has_room(&self) -> bool {
        self.open.len() < self.limit
    }

    pub(super) fn fds(&self) -> usize {
        self.fds
    }

    pub(super) fn len(&self) -> usize {
        self.open.len()
    }

    /// Handle numbers are never reused, so a stale `fh` cannot reach someone else's file.
    pub(super) fn insert(&mut self, handle: Handle) -> u64 {
        let fh = self.next_fh;
        self.next_fh += 1;
        self.fds += handle.fds;
        self.open.insert(fh, handle);
        fh
    }

    pub(super) fn get(&self, fh: u64) -> Option<&Handle> {
        self.open.get(&fh)
    }

    /// A handle that is gone already gave its descriptors back with it.
    pub(super) fn shed_fds(&mut self, fh: u64, fds: usize) {
        if let Some(handle) = self.open.get_mut(&fh) {
            let shed = fds.min(handle.fds);
            handle.fds -= shed;
            self.fds -= shed;
        }
    }

    pub(super) fn remove(&mut self, fh: u64) -> Option<Handle> {
        let handle = self.open.remove(&fh)?;
        self.fds -= handle.fds;
        Some(handle)
    }

    /// Takes out the handles of the given shares, for the caller to close outside its lock.
    pub(super) fn purge_shares(&mut self, generations: &[u64]) -> Vec<Handle> {
        let fhs: Vec<u64> = self
            .open
            .iter()
            .filter(|(_, handle)| {
                handle
                    .share
                    .as_ref()
                    .is_some_and(|share| generations.contains(&share.id))
            })
            .map(|(&fh, _)| fh)
            .collect();
        fhs.into_iter().filter_map(|fh| self.remove(fh)).collect()
    }

    /// Takes out the handles on the given nodes, for the caller to close outside its lock.
    pub(super) fn purge_nodes(&mut self, nodes: &HashSet<NodeId>) -> Vec<Handle> {
        let fhs: Vec<u64> = self
            .open
            .iter()
            .filter(|(_, handle)| nodes.contains(&handle.node))
            .map(|(&fh, _)| fh)
            .collect();
        fhs.into_iter().filter_map(|fh| self.remove(fh)).collect()
    }

    pub(super) fn clear(&mut self) -> Vec<Handle> {
        self.fds = 0;
        self.open.drain().map(|(_, handle)| handle).collect()
    }
}
