//! A queue between threads that keeps only the newest: whoever fills it never waits, and what a
//! slow reader missed is dropped instead of coming late.

use std::collections::VecDeque;
use std::sync::Mutex;

pub(crate) struct Latest<T> {
    waiting: Mutex<VecDeque<T>>,
    most: usize,
}

impl<T> Latest<T> {
    pub fn new(most: usize) -> Self {
        Self {
            waiting: Mutex::new(VecDeque::new()),
            most,
        }
    }

    /// Whether the reader is to be told: something else that waits already told it.
    #[must_use]
    pub fn push(&self, item: T) -> bool {
        let mut waiting = self.lock();
        let was_empty = waiting.is_empty();
        if waiting.len() >= self.most {
            waiting.pop_front();
        }
        waiting.push_back(item);
        was_empty
    }

    pub fn take(&self) -> VecDeque<T> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<T>> {
        self.waiting
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_in_order_and_tells_once() {
        let queue = Latest::new(3);
        assert!(queue.push(1));
        assert!(!queue.push(2));
        for item in 3..=10 {
            assert!(!queue.push(item));
        }
        assert_eq!(queue.take(), [8, 9, 10]);
        assert!(queue.take().is_empty());
        assert!(queue.push(11));
        assert_eq!(queue.take(), [11]);
    }
}
