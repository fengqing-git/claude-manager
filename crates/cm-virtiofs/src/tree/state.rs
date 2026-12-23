//! Everything behind the tree's one lock. Nothing here makes a blocking system call, so a folder
//! on an unresponsive disk holds up only the operations that actually touch it.

use std::collections::{BTreeMap, HashSet};
use std::os::fd::OwnedFd;
use std::sync::Arc;

use nix::errno::Errno;
use nix::sys::stat::FileStat;

use super::attr;
use super::fd_cache::FdCache;
use super::fd_pressure::{Pressure, PressureNote};
use super::handles::{Handle, HandleKind, Handles};
use super::hidden::Known;
use super::nodes::NodeTable;
use super::share::ShareState;
use super::view::View;
use super::{Limits, NodeId};

pub(super) struct State {
    pub(super) shares: BTreeMap<String, Arc<ShareState>>,
    pub(super) nodes: NodeTable,
    pub(super) handles: Handles,
    /// The most descriptors open handles and their pins may hold: `Limits::handle_fds`.
    handle_fds: usize,
    pub(super) cache: FdCache,
    /// Bumped by each `replace`, so a slow older one cannot undo a newer one.
    pub(super) epoch: u64,
    pub(super) next_share_id: u64,
    /// What the last `replace` found of the hidden folders.
    pub(super) known: Arc<Known>,
    /// Things whose drop may close an fd: dropped only after the lock is released.
    garbage: Vec<Box<dyn Send>>,
    pressure: Pressure,
    /// For the log, written only after the lock is released.
    notes: Vec<PressureNote>,
}

/// A file handle checked to belong to the node the request named.
pub(super) struct OpenFile {
    pub(super) fd: Arc<OwnedFd>,
    pub(super) is_writable: bool,
    pub(super) is_append: bool,
    pub(super) share: Arc<ShareState>,
}

impl State {
    pub(super) fn new(limits: &Limits) -> Self {
        Self {
            shares: BTreeMap::new(),
            nodes: NodeTable::new(limits.nodes),
            handles: Handles::new(limits.handles),
            handle_fds: limits.handle_fds,
            cache: FdCache::new(limits.fd_cache),
            epoch: 0,
            next_share_id: 1,
            known: Arc::default(),
            garbage: Vec::new(),
            pressure: Pressure::default(),
            notes: Vec::new(),
        }
    }

    pub(super) fn discard(&mut self, thing: impl Send + 'static) {
        self.garbage.push(Box::new(thing));
    }

    /// Moves removed nodes' cached fds to the garbage, and hands the garbage over.
    pub(super) fn take_garbage(&mut self) -> Vec<Box<dyn Send>> {
        for (id, node) in std::mem::take(&mut self.nodes.removed) {
            if let Some(fd) = self.cache.remove(id) {
                self.garbage.push(Box::new(fd));
            }
            self.garbage.push(Box::new(node));
        }
        std::mem::take(&mut self.garbage)
    }

    pub(super) fn take_notes(&mut self) -> Vec<PressureNote> {
        std::mem::take(&mut self.notes)
    }

    /// Tells the pressure what the handles hold now.
    fn observe_handles(&mut self) {
        let note = self
            .pressure
            .observe(self.handle_fds(), self.handle_fds, self.handles.len());
        self.notes.extend(note);
    }

    fn note_refusal(&mut self) {
        let note = self.pressure.refuse(
            self.handle_fds(),
            self.handle_fds,
            self.handles.len(),
            std::time::Instant::now(),
        );
        self.notes.extend(note);
    }

    /// Caches `fd` if the node is still there; it may have been forgotten or revoked meanwhile.
    pub(super) fn cache_fd(&mut self, id: NodeId, fd: Arc<OwnedFd>) {
        if self.nodes.get(id).is_some() {
            let evicted = self.cache.insert(id, fd);
            self.discard(evicted);
        }
    }

    pub(super) fn shed_fds(&mut self) {
        let shed = self.cache.shed_half();
        self.discard(shed);
    }

    pub(super) fn file(&self, node: NodeId, fh: u64) -> Result<OpenFile, Errno> {
        let handle = self.handles.get(fh).ok_or(Errno::ESTALE)?;
        if handle.node != node {
            return Err(Errno::EBADF);
        }
        match (&handle.kind, &handle.share) {
            (
                HandleKind::File {
                    fd,
                    is_writable,
                    is_append,
                },
                Some(share),
            ) => Ok(OpenFile {
                fd: fd.clone(),
                is_writable: *is_writable,
                is_append: *is_append,
                share: share.clone(),
            }),
            _ => Err(Errno::EBADF),
        }
    }

    /// Descriptors held by open handles and the pins they put on their nodes. Together with
    /// the cache's, this bounds what the guest can make the process hold.
    pub(super) fn handle_fds(&self) -> usize {
        self.handles.fds() + self.nodes.pins()
    }

    /// Whether a handle holding `fds` descriptors of its own (and perhaps a pin) still fits.
    pub(super) fn has_handle_room(&self, fds: usize) -> bool {
        self.handles.has_room() && self.handle_fds() + fds <= self.handle_fds
    }

    /// `has_handle_room`, noting a refusal for the log.
    pub(super) fn check_handle_room(&mut self, fds: usize) -> bool {
        let has_room = self.has_handle_room(fds);
        if !has_room {
            self.note_refusal();
        }
        has_room
    }

    /// Registers an open handle holding `fds` descriptors of its own, and pins `pin` to its node
    /// so the node stays usable even after its name is gone. A file is pinned with its own fd,
    /// a directory with its node's.
    pub(super) fn add_handle(
        &mut self,
        node: NodeId,
        share: Option<Arc<ShareState>>,
        kind: HandleKind,
        fds: usize,
        pin: Option<Arc<OwnedFd>>,
    ) -> Result<u64, Errno> {
        let handle = Handle {
            node,
            share,
            kind,
            fds,
        };
        let is_handle_fd = match (&pin, handle.own_fd()) {
            (Some(pin), Some(own)) => Arc::ptr_eq(pin, own),
            _ => false,
        };
        let pin_cost = usize::from(pin.is_some() && !is_handle_fd && self.nodes.needs_pin(node));
        let added = if self.has_handle_room(fds + pin_cost) {
            match pin {
                Some(pin) => self.nodes.add_handle(node, pin, is_handle_fd),
                None => Ok(()),
            }
        } else {
            Err(Errno::EMFILE)
        };
        match added {
            Ok(()) => {
                let fh = self.handles.insert(handle);
                self.observe_handles();
                Ok(fh)
            }
            Err(error) => {
                if error == Errno::EMFILE {
                    self.note_refusal();
                }
                self.discard(handle);
                Err(error)
            }
        }
    }

    /// The handle has closed `fds` descriptors of its own (a directory's first listing).
    pub(super) fn shed_handle_fds(&mut self, fh: u64, fds: usize) {
        self.handles.shed_fds(fh, fds);
        self.observe_handles();
    }

    /// Closes the handle if it is of the kind expected.
    pub(super) fn release(&mut self, fh: u64, is_directory: bool) -> Result<(), Errno> {
        let handle = self.handles.get(fh).ok_or(Errno::ESTALE)?;
        if matches!(handle.kind, HandleKind::Directory(_)) != is_directory {
            return Err(Errno::EBADF);
        }
        let handle = self.handles.remove(fh).ok_or(Errno::ESTALE)?;
        let unpinned = self.nodes.remove_handle(handle.node, handle.own_fd());
        self.discard(unpinned);
        self.discard(handle);
        self.observe_handles();
        Ok(())
    }

    /// Takes the given shares' nodes, handles and cached fds out of service.
    pub(super) fn revoke(&mut self, generations: &[u64]) {
        let handles = self.handles.purge_shares(generations);
        self.discard(handles);
        self.nodes.purge_shares(generations);
        self.observe_handles();
    }

    /// Takes out of service every library folder the view's rules no longer show, with all
    /// below it, as if its share had gone: the account lost that shared folder.
    pub(super) fn revoke_unmapped(&mut self, library: &ShareState, view: &View) {
        let unmapped: HashSet<NodeId> = self
            .nodes
            .tops_of(library.id)
            .into_iter()
            .filter(|(_, name)| {
                std::str::from_utf8(name)
                    .ok()
                    .and_then(|name| view.guest_name(name))
                    .is_none()
            })
            .map(|(id, _)| id)
            .collect();
        self.revoke_below(&unmapped);
    }

    /// Takes out of service one folder of `share`, with all below it.
    pub(super) fn revoke_inode(&mut self, share: &ShareState, stat: &FileStat) {
        let key = (share.id, attr::device(stat), stat.st_ino);
        if let Some(id) = self.nodes.by_inode(key) {
            self.revoke_below(&HashSet::from([id]));
        }
    }

    fn revoke_below(&mut self, tops: &HashSet<NodeId>) {
        if tops.is_empty() {
            return;
        }
        let gone = self.nodes.purge_below(tops);
        let handles = self.handles.purge_nodes(&gone);
        self.discard(handles);
        self.observe_handles();
    }

    /// Back to the state before the first INIT; the share list stays.
    pub(super) fn reset(&mut self) {
        let handles = self.handles.clear();
        self.discard(handles);
        let cached = self.cache.clear();
        self.discard(cached);
        let nodes = self.nodes.clear();
        self.discard(nodes);
        self.observe_handles();
    }
}
