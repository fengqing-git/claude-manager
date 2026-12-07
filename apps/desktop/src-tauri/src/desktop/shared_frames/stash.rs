//! Frames that could not be posted in shared memory, kept until the page fetches them.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;

/// Most frames kept at once. Two per surface are in flight, so this is far above real use.
pub(super) const MAX_FRAMES: usize = 16;

/// Most bytes kept at once: a few of the largest frames.
pub(super) const MAX_BYTES: usize = 128 << 20;

type Key = (String, u32, usize);

#[derive(Default)]
pub(super) struct Stash {
    frames: HashMap<Key, Vec<u8>>,
    bytes: usize,
}

impl Stash {
    /// Keeps `bytes` as message `index` of `channel` of `label`; false when that would pass
    /// either limit.
    pub(super) fn put(&mut self, label: &str, channel: u32, index: usize, bytes: Vec<u8>) -> bool {
        let key = (label.to_owned(), channel, index);
        if self.frames.contains_key(&key)
            || self.frames.len() >= MAX_FRAMES
            || self.bytes + bytes.len() > MAX_BYTES
        {
            return false;
        }
        self.bytes += bytes.len();
        self.frames.insert(key, bytes);
        true
    }

    /// Hands the frame over; it is gone afterwards.
    pub(super) fn take(&mut self, label: &str, channel: u32, index: usize) -> Option<Vec<u8>> {
        let bytes = self.frames.remove(&(label.to_owned(), channel, index))?;
        self.bytes -= bytes.len();
        Some(bytes)
    }

    pub(super) fn clear(&mut self, label: &str) {
        self.frames.retain(|(owner, ..), _| owner != label);
        self.bytes = self.frames.values().map(Vec::len).sum();
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.frames.len()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_frame_is_taken_once() {
        let mut stash = Stash::default();
        assert!(stash.put("desktop-1", 5, 3, vec![1, 2, 3]));
        assert_eq!(stash.take("desktop-1", 6, 3), None);
        assert_eq!(stash.take("desktop-2", 5, 3), None);
        assert_eq!(stash.take("desktop-1", 5, 3), Some(vec![1, 2, 3]));
        assert_eq!(stash.take("desktop-1", 5, 3), None);
        assert_eq!(stash.len(), 0);
    }

    #[test]
    fn it_holds_a_bounded_number_of_frames() {
        let mut stash = Stash::default();
        for index in 0..MAX_FRAMES {
            assert!(stash.put("desktop-1", 5, index, vec![0]));
        }
        assert!(!stash.put("desktop-1", 5, MAX_FRAMES, vec![0]));
        assert!(stash.take("desktop-1", 5, 0).is_some());
        assert!(stash.put("desktop-1", 5, MAX_FRAMES, vec![0]));
    }

    #[test]
    fn it_holds_a_bounded_number_of_bytes() {
        let mut stash = Stash::default();
        assert!(stash.put("desktop-1", 5, 0, vec![0; MAX_BYTES - 1]));
        assert!(!stash.put("desktop-1", 5, 1, vec![0; 2]));
        assert!(stash.take("desktop-1", 5, 0).is_some());
        assert!(stash.put("desktop-1", 5, 1, vec![0; MAX_BYTES]));
    }

    #[test]
    fn a_second_frame_for_the_same_message_is_refused() {
        let mut stash = Stash::default();
        assert!(stash.put("desktop-1", 5, 0, vec![1]));
        assert!(!stash.put("desktop-1", 5, 0, vec![2]));
        assert_eq!(stash.take("desktop-1", 5, 0), Some(vec![1]));
    }

    #[test]
    fn clearing_a_window_keeps_the_others() {
        let mut stash = Stash::default();
        stash.put("desktop-1", 5, 0, vec![1; 10]);
        stash.put("desktop-2", 5, 0, vec![2; 10]);
        stash.clear("desktop-1");
        assert_eq!(stash.take("desktop-1", 5, 0), None);
        assert_eq!(stash.take("desktop-2", 5, 0), Some(vec![2; 10]));
        assert!(stash.put("desktop-2", 5, 1, vec![0; MAX_BYTES]));
    }
}
