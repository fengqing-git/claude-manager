//! The native elements behind the numbers the tools hand out, kept per connection.

use std::collections::{HashMap, VecDeque};

use super::ElementRef;

/// Elements kept per connection before the oldest are dropped.
pub(crate) const CAPACITY: usize = 4000;

/// Hands out increasing numbers for handles and keeps the newest `capacity` of them.
pub(crate) struct ElementCache<T> {
    entries: HashMap<u64, T>,
    /// Ids in the order they were handed out; may still list removed ones.
    order: VecDeque<u64>,
    next_id: u64,
    capacity: usize,
}

impl<T> ElementCache<T> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            next_id: 1,
            capacity: capacity.max(1),
        }
    }

    pub(crate) fn insert(&mut self, handle: T) -> ElementRef {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.insert(id, handle);
        self.order.push_back(id);
        while self.entries.len() > self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        // Removed ids linger in `order`; drop them once they outnumber the live ones.
        if self.order.len() > self.capacity * 2 {
            let entries = &self.entries;
            self.order.retain(|id| entries.contains_key(id));
        }
        ElementRef(id)
    }

    pub(crate) fn get(&self, element: ElementRef) -> Option<&T> {
        self.entries.get(&element.0)
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn remove(&mut self, element: ElementRef) {
        self.entries.remove(&element.0);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_out_increasing_ids_starting_at_one() {
        let mut cache = ElementCache::new(10);
        assert_eq!(cache.insert("a"), ElementRef(1));
        assert_eq!(cache.insert("b"), ElementRef(2));
        assert_eq!(cache.get(ElementRef(2)), Some(&"b"));
    }

    #[test]
    fn drops_the_oldest_beyond_capacity() {
        let mut cache = ElementCache::new(3);
        for handle in 0..5 {
            cache.insert(handle);
        }
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(ElementRef(1)), None);
        assert_eq!(cache.get(ElementRef(2)), None);
        assert_eq!(cache.get(ElementRef(3)), Some(&2));
        assert_eq!(cache.get(ElementRef(5)), Some(&4));
    }

    #[test]
    fn removed_ids_do_not_count_against_capacity() {
        let mut cache = ElementCache::new(2);
        let first = cache.insert(1);
        cache.remove(first);
        cache.insert(2);
        cache.insert(3);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(ElementRef(2)), Some(&2));
        for handle in 0..100 {
            cache.insert(handle);
        }
        assert!(cache.order.len() <= 4);
        assert_eq!(cache.len(), 2);
    }
}
