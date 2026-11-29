//! A least-recently-used cache of open node fds, because a guest can cache far more inodes than a
//! process can hold descriptors.

use std::collections::{BTreeMap, HashMap};
use std::os::fd::OwnedFd;
use std::sync::Arc;

use super::NodeId;

pub(super) struct FdCache {
    capacity: usize,
    clock: u64,
    by_node: HashMap<NodeId, (Arc<OwnedFd>, u64)>,
    by_age: BTreeMap<u64, NodeId>,
}

impl FdCache {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            clock: 0,
            by_node: HashMap::new(),
            by_age: BTreeMap::new(),
        }
    }

    pub(super) fn get(&mut self, node: NodeId) -> Option<Arc<OwnedFd>> {
        let (fd, age) = self.by_node.get_mut(&node)?;
        self.clock += 1;
        self.by_age.remove(age);
        self.by_age.insert(self.clock, node);
        *age = self.clock;
        Some(fd.clone())
    }

    /// Returns what fell out, for the caller to close outside its lock.
    pub(super) fn insert(&mut self, node: NodeId, fd: Arc<OwnedFd>) -> Vec<Arc<OwnedFd>> {
        let mut evicted: Vec<_> = self.remove(node).into_iter().collect();
        self.clock += 1;
        self.by_node.insert(node, (fd, self.clock));
        self.by_age.insert(self.clock, node);
        while self.by_node.len() > self.capacity {
            match self.pop_oldest() {
                Some(fd) => evicted.push(fd),
                None => break,
            }
        }
        evicted
    }

    pub(super) fn remove(&mut self, node: NodeId) -> Option<Arc<OwnedFd>> {
        let (fd, age) = self.by_node.remove(&node)?;
        self.by_age.remove(&age);
        Some(fd)
    }

    /// Gives back the older half, for when the process ran out of descriptors.
    pub(super) fn shed_half(&mut self) -> Vec<Arc<OwnedFd>> {
        let count = self.by_node.len().div_ceil(2);
        (0..count).filter_map(|_| self.pop_oldest()).collect()
    }

    pub(super) fn clear(&mut self) -> Vec<Arc<OwnedFd>> {
        self.by_age.clear();
        self.by_node.drain().map(|(_, (fd, _))| fd).collect()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.by_node.len()
    }

    fn pop_oldest(&mut self) -> Option<Arc<OwnedFd>> {
        let (_, node) = self.by_age.pop_first()?;
        self.by_node.remove(&node).map(|(fd, _)| fd)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    fn fd() -> Arc<OwnedFd> {
        Arc::new(OwnedFd::from(File::open("/").expect("open /")))
    }

    #[test]
    fn evicts_the_least_recently_used_node() {
        let mut cache = FdCache::new(2);
        cache.insert(1, fd());
        cache.insert(2, fd());
        assert!(cache.get(1).is_some());
        let evicted = cache.insert(3, fd());
        assert_eq!(evicted.len(), 1);
        assert!(cache.get(2).is_none());
        assert!(cache.get(1).is_some());
        assert!(cache.get(3).is_some());
    }

    #[test]
    fn replacing_a_node_does_not_grow_the_cache() {
        let mut cache = FdCache::new(2);
        cache.insert(1, fd());
        let evicted = cache.insert(1, fd());
        assert_eq!(evicted.len(), 1);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn shedding_keeps_the_newest_half() {
        let mut cache = FdCache::new(8);
        for node in 1..=4 {
            cache.insert(node, fd());
        }
        assert_eq!(cache.shed_half().len(), 2);
        assert!(cache.get(1).is_none());
        assert!(cache.get(4).is_some());
    }
}
