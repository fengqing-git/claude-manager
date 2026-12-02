//! How often, and how much at once, the tools of a run may be used.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Limits {
    /// When what is counted under a name was done lately.
    made: Mutex<HashMap<String, VecDeque<Instant>>>,
    slots: Mutex<HashMap<String, Arc<Semaphore>>>,
}

fn lock<T>(table: &Mutex<T>) -> MutexGuard<'_, T> {
    table.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Limits {
    /// Counts one more of `what`; `false` past `most` a minute.
    pub(super) fn within(&self, what: &str, most: usize) -> bool {
        let mut made = lock(&self.made);
        let now = Instant::now();
        let is_recent = |at: &Instant| now.duration_since(*at) <= MINUTE;
        made.retain(|_, made| made.back().is_some_and(is_recent));
        let recent = made.entry(what.to_owned()).or_default();
        while recent.front().is_some_and(|at| !is_recent(at)) {
            recent.pop_front();
        }
        if recent.len() >= most {
            return false;
        }
        recent.push_back(now);
        true
    }

    /// One of the `most` things `what` may have under way at once, until the permit goes.
    pub(super) fn slot(&self, what: &str, most: usize) -> Option<OwnedSemaphorePermit> {
        let mut slots = lock(&self.slots);
        slots.retain(|_, slots| Arc::strong_count(slots) > 1);
        let slots = slots
            .entry(what.to_owned())
            .or_insert_with(|| Arc::new(Semaphore::new(most)));
        Arc::clone(slots).try_acquire_owned().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_a_minute_for_each_name_by_itself() {
        let limits = Limits::default();
        assert!(limits.within("one", 2) && limits.within("one", 2));
        assert!(!limits.within("one", 2));
        assert!(limits.within("two", 2));
        tokio::time::advance(MINUTE + Duration::from_secs(1)).await;
        assert!(limits.within("one", 2));
    }

    #[test]
    fn a_slot_is_free_once_its_permit_goes() {
        let limits = Limits::default();
        let held = limits.slot("goal", 1).unwrap();
        assert!(limits.slot("goal", 1).is_none());
        assert!(limits.slot("another", 1).is_some());
        drop(held);
        assert!(limits.slot("goal", 1).is_some());
    }
}
