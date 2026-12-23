//! The node table: bookkeeping only, with no system calls, so it can sit behind one lock.
//!
//! A node remembers where it lives (`parent` + `name`) rather than holding an fd. Its parent stays
//! alive for as long as it does, so the path back to a share root can always be walked again.

use std::collections::HashSet;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use nix::errno::Errno;

use super::attr::{Kind, OwnerOverride};
use super::share::ShareState;
use super::table::{Key, Table};
use super::{NodeId, ROOT_NODE};

/// (share generation, st_dev, st_ino). The share is part of the key because the same file linked
/// into two shares must keep each share's read-only flag and revocation.
type InodeKey = (u64, u64, u64);

impl Key for NodeId {
    fn number(&self) -> u64 {
        *self
    }
}

impl Key for InodeKey {
    fn number(&self) -> u64 {
        self.2
    }
}

pub(super) struct Node {
    pub(super) share: Arc<ShareState>,
    pub(super) dev: u64,
    pub(super) ino: u64,
    pub(super) kind: Kind,
    pub(super) parent: NodeId,
    pub(super) name: Box<[u8]>,
    pub(super) chown: OwnerOverride,
    /// The fd that keeps this node reachable without its name: the share's root fd, or one from
    /// an open handle (the file may already be unlinked).
    pub(super) pinned_fd: Option<Arc<OwnedFd>>,
    /// Whether `pinned_fd` counts in [`NodeTable::pins`]: it is neither the share's root fd nor
    /// a descriptor an open handle already counts as its own.
    is_pin_counted: bool,
    is_share_root: bool,
    lookups: u64,
    children: u64,
    open_handles: u64,
}

impl Node {
    fn inode_key(&self) -> InodeKey {
        (self.share.id, self.dev, self.ino)
    }

    pub(super) fn is_share_root(&self) -> bool {
        self.is_share_root
    }
}

pub(super) struct NewNode<'a> {
    pub(super) share: &'a Arc<ShareState>,
    pub(super) dev: u64,
    pub(super) ino: u64,
    pub(super) kind: Kind,
    pub(super) parent: NodeId,
    pub(super) name: &'a [u8],
}

pub(super) struct NodeTable {
    limit: usize,
    next_id: NodeId,
    nodes: Table<NodeId, Node>,
    by_inode: Table<InodeKey, NodeId>,
    /// How many nodes hold a pin that counts against the handles' descriptor budget.
    pins: usize,
    /// Nodes that have just gone away; the caller closes their fds outside its lock.
    pub(super) removed: Vec<(NodeId, Node)>,
}

impl NodeTable {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            next_id: ROOT_NODE + 1,
            nodes: Table::default(),
            by_inode: Table::default(),
            pins: 0,
            removed: Vec::new(),
        }
    }

    pub(super) fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub(super) fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(&id)
    }

    pub(super) fn by_inode(&self, key: InodeKey) -> Option<NodeId> {
        self.by_inode.get(&key).copied()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.nodes.len()
    }

    pub(super) fn pins(&self) -> usize {
        self.pins
    }

    /// Takes a node out of the table's accounting, for the caller to close outside its lock.
    fn retire(&mut self, id: NodeId, node: Node) {
        if node.is_pin_counted {
            self.pins -= 1;
        }
        self.removed.push((id, node));
    }

    /// The root fd of the share a node sits directly in, when that share is not its parent
    /// node's: a conversation library's folders hang below the view's root but live in the
    /// library.
    pub(super) fn foreign_root(&self, node: &Node) -> Option<Arc<OwnedFd>> {
        let parent = self.nodes.get(&node.parent)?;
        (parent.share.id != node.share.id).then(|| node.share.root_fd.clone())
    }

    /// The nodes of share generation `share` that sit directly in its root, with their names.
    pub(super) fn tops_of(&self, share: u64) -> Vec<(NodeId, Box<[u8]>)> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.share.id == share && self.foreign_root(node).is_some())
            .map(|(&id, node)| (id, node.name.clone()))
            .collect()
    }

    /// Drops the given nodes and everything below them at once, without regard to reference
    /// counts, and says which went.
    pub(super) fn purge_below(&mut self, tops: &HashSet<NodeId>) -> HashSet<NodeId> {
        let gone: HashSet<NodeId> = self
            .nodes
            .iter()
            .map(|(&id, _)| id)
            .filter(|&id| self.has_ancestor_in(id, tops))
            .collect();
        let mut parents = Vec::new();
        for &id in &gone {
            let Some(node) = self.nodes.remove(&id) else {
                continue;
            };
            let key = node.inode_key();
            if self.by_inode.get(&key) == Some(&id) {
                self.by_inode.remove(&key);
            }
            if !gone.contains(&node.parent) {
                parents.push(node.parent);
            }
            self.retire(id, node);
        }
        for parent in parents {
            if let Some(node) = self.nodes.get_mut(&parent) {
                node.children = node.children.saturating_sub(1);
            }
            self.collect_if_unused(parent);
        }
        gone
    }

    fn has_ancestor_in(&self, mut current: NodeId, ancestors: &HashSet<NodeId>) -> bool {
        while current != ROOT_NODE {
            if ancestors.contains(&current) {
                return true;
            }
            match self.nodes.get(&current) {
                Some(node) => current = node.parent,
                None => return false,
            }
        }
        false
    }

    /// Finds the node for this inode or makes one, counts one lookup, and records this name as
    /// its most recently seen location.
    pub(super) fn upsert(&mut self, new: NewNode<'_>) -> Result<NodeId, Errno> {
        if new.parent != ROOT_NODE && !self.nodes.contains_key(&new.parent) {
            return Err(Errno::ESTALE);
        }
        let key = (new.share.id, new.dev, new.ino);
        if let Some(&id) = self.by_inode.get(&key) {
            let existing = self.nodes.get(&id).map(|node| node.kind);
            if existing == Some(new.kind) {
                self.relocate(id, new.parent, new.name);
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.lookups = node.lookups.saturating_add(1);
                }
                return Ok(id);
            }
            // The inode number came back as another type. Giving it the old nodeid would make
            // the guest kernel mark the inode bad, so the old node keeps only its id.
            self.by_inode.remove(&key);
        }
        self.insert(new, 1)
    }

    /// The node for a share's root. It has no host parent; its fd lives as long as the share.
    pub(super) fn upsert_share_root(
        &mut self,
        share: &Arc<ShareState>,
        dev: u64,
        ino: u64,
    ) -> Result<NodeId, Errno> {
        let key = (share.id, dev, ino);
        if let Some(&id) = self.by_inode.get(&key)
            && let Some(node) = self.nodes.get_mut(&id)
        {
            node.lookups = node.lookups.saturating_add(1);
            return Ok(id);
        }
        let id = self.insert(
            NewNode {
                share,
                dev,
                ino,
                kind: Kind::Directory,
                parent: ROOT_NODE,
                name: share.key.as_bytes(),
            },
            1,
        )?;
        if let Some(node) = self.nodes.get_mut(&id) {
            node.is_share_root = true;
            node.pinned_fd = Some(share.root_fd.clone());
        }
        Ok(id)
    }

    fn insert(&mut self, new: NewNode<'_>, lookups: u64) -> Result<NodeId, Errno> {
        if self.nodes.len() >= self.limit {
            return Err(Errno::ENFILE);
        }
        let id = self.next_id;
        self.next_id += 1;
        let node = Node {
            share: new.share.clone(),
            dev: new.dev,
            ino: new.ino,
            kind: new.kind,
            parent: new.parent,
            name: new.name.into(),
            chown: OwnerOverride::default(),
            pinned_fd: None,
            is_pin_counted: false,
            is_share_root: false,
            lookups,
            children: 0,
            open_handles: 0,
        };
        self.by_inode.insert(node.inode_key(), id);
        self.nodes.insert(id, node);
        if let Some(parent) = self.nodes.get_mut(&new.parent) {
            parent.children += 1;
        }
        Ok(id)
    }

    /// Records the inode's new location, if a node for it exists.
    pub(super) fn relocate_inode(&mut self, key: InodeKey, parent: NodeId, name: &[u8]) {
        if let Some(&id) = self.by_inode.get(&key) {
            self.relocate(id, parent, name);
        }
    }

    fn relocate(&mut self, id: NodeId, parent: NodeId, name: &[u8]) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if node.is_share_root || (node.parent == parent && *node.name == *name) {
            return;
        }
        if parent != ROOT_NODE && !self.nodes.contains_key(&parent) {
            return;
        }
        // The table can lag behind moves made on the host. A loop would make the walk back to
        // the share root endless, so this one stale location is simply left out.
        if node.kind == Kind::Directory && self.is_same_or_ancestor(id, parent) {
            return;
        }
        let old_parent = node.parent;
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = parent;
            node.name = name.into();
        }
        if old_parent != parent {
            if let Some(new_parent) = self.nodes.get_mut(&parent) {
                new_parent.children += 1;
            }
            if let Some(old) = self.nodes.get_mut(&old_parent) {
                old.children = old.children.saturating_sub(1);
            }
            self.collect_if_unused(old_parent);
        }
    }

    fn is_same_or_ancestor(&self, ancestor: NodeId, mut current: NodeId) -> bool {
        while current != ROOT_NODE {
            if current == ancestor {
                return true;
            }
            match self.nodes.get(&current) {
                Some(node) => current = node.parent,
                None => return false,
            }
        }
        false
    }

    /// Anything unknown (already revoked, or made up by the guest) is ignored: FORGET has no reply.
    pub(super) fn forget(&mut self, id: NodeId, count: u64) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.lookups = node.lookups.saturating_sub(count);
            self.collect_if_unused(id);
        }
    }

    /// Whether pinning the node with a descriptor that is not a handle's own would hold one
    /// more against the budget.
    pub(super) fn needs_pin(&self, id: NodeId) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| node.pinned_fd.is_none())
    }

    /// `is_handle_fd` says whether `fd` is the new handle's own descriptor, already counted
    /// with the handle.
    pub(super) fn add_handle(
        &mut self,
        id: NodeId,
        fd: Arc<OwnedFd>,
        is_handle_fd: bool,
    ) -> Result<(), Errno> {
        let node = self.nodes.get_mut(&id).ok_or(Errno::ESTALE)?;
        node.open_handles += 1;
        if node.pinned_fd.is_none() {
            node.pinned_fd = Some(fd);
            node.is_pin_counted = !is_handle_fd;
            self.pins += usize::from(!is_handle_fd);
        }
        Ok(())
    }

    /// Returns the fd that stopped being pinned, for the caller to close outside its lock.
    /// `released` is the closed handle's own descriptor: if the node is still pinned with it, the
    /// pin now holds it open alone, and counts.
    pub(super) fn remove_handle(
        &mut self,
        id: NodeId,
        released: Option<&Arc<OwnedFd>>,
    ) -> Option<Arc<OwnedFd>> {
        let node = self.nodes.get_mut(&id)?;
        node.open_handles = node.open_handles.saturating_sub(1);
        let mut unpinned = None;
        if node.open_handles == 0 && !node.is_share_root {
            unpinned = node.pinned_fd.take();
            if std::mem::take(&mut node.is_pin_counted) {
                self.pins -= 1;
            }
        } else if !node.is_pin_counted
            && let (Some(released), Some(pin)) = (released, &node.pinned_fd)
            && Arc::ptr_eq(released, pin)
        {
            node.is_pin_counted = true;
            self.pins += 1;
        }
        self.collect_if_unused(id);
        unpinned
    }

    /// Drops every node of the given shares at once, without regard to reference counts.
    pub(super) fn purge_shares(&mut self, generations: &[u64]) {
        let ids: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|(_, node)| generations.contains(&node.share.id))
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            if let Some(node) = self.nodes.remove(&id) {
                self.retire(id, node);
            }
        }
        self.by_inode.retain(|key, _| !generations.contains(&key.0));
    }

    /// Forgets everything, and returns it for the caller to drop outside its lock. Node ids keep
    /// counting, so an id from before never comes back.
    pub(super) fn clear(&mut self) -> (Table<NodeId, Node>, Table<InodeKey, NodeId>) {
        self.pins = 0;
        (
            std::mem::take(&mut self.nodes),
            std::mem::take(&mut self.by_inode),
        )
    }

    fn collect_if_unused(&mut self, mut id: NodeId) {
        while id != ROOT_NODE {
            let Some(node) = self.nodes.get(&id) else {
                return;
            };
            if node.lookups > 0 || node.children > 0 || node.open_handles > 0 {
                return;
            }
            let Some(node) = self.nodes.remove(&id) else {
                return;
            };
            let key = node.inode_key();
            if self.by_inode.get(&key) == Some(&id) {
                self.by_inode.remove(&key);
            }
            let parent = node.parent;
            self.retire(id, node);
            let Some(parent_node) = self.nodes.get_mut(&parent) else {
                return;
            };
            parent_node.children = parent_node.children.saturating_sub(1);
            id = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::super::share::Role;
    use super::*;

    const FILES: u64 = 200_000;

    fn share() -> Arc<ShareState> {
        Arc::new(ShareState {
            id: 1,
            key: "share".into(),
            path: "/".into(),
            read_only: false,
            root_fd: Arc::new(File::open("/").expect("open /").into()),
            root_dev: 1,
            root_ino: 1,
            role: Role::Folder,
            hidden: Vec::new(),
            refusals: Default::default(),
        })
    }

    /// A share with `FILES` files the guest has looked up once each.
    fn looked_up(share: &Arc<ShareState>) -> (NodeTable, Vec<NodeId>) {
        let mut table = NodeTable::new(usize::MAX);
        let parent = table.upsert_share_root(share, 1, 1).expect("root");
        let files = (0..FILES).map(|file| {
            let file = NewNode {
                share,
                dev: 1,
                ino: 100 + file,
                kind: Kind::Regular,
                parent,
                name: b"file",
            };
            table.upsert(file).expect("file")
        });
        let files = files.collect();
        (table, files)
    }

    fn room(table: &NodeTable) -> usize {
        let parts = table.nodes.room().into_iter().chain(table.by_inode.room());
        parts.sum()
    }

    #[test]
    fn files_the_guest_forgets_give_their_room_back() {
        let (mut table, files) = looked_up(&share());
        let full = room(&table);
        let (kept, forgotten) = files.split_at(1_000);
        for &id in forgotten {
            table.forget(id, 1);
            assert_eq!(std::mem::take(&mut table.removed).len(), 1);
        }
        let left = room(&table);
        assert!(left < full / 4, "{left} of {full} bytes");
        assert!(kept.iter().all(|&id| table.get(id).is_some()));
        assert!((0..1_000).all(|file| table.by_inode((1, 1, 100 + file)).is_some()));
    }

    #[test]
    fn a_new_session_starts_without_the_old_ones_room() {
        let share = share();
        let (mut table, files) = looked_up(&share);
        let (nodes, _) = table.clear();
        assert_eq!(nodes.len(), files.len() + 1);
        assert_eq!((table.len(), room(&table)), (0, 0));
        assert!(table.removed.is_empty());
        let root = table.upsert_share_root(&share, 1, 1).expect("root");
        assert!(files.iter().all(|&old| old < root), "an old id came back");
    }
}
