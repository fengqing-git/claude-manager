//! Keeps the same news from going into a goal's conversation again and again, such as when it
//! never sees Claude Code take it: a few times at once, then only now and then. And news a
//! goal was not told because its account stopped does not start that account again, and none
//! goes to a goal the person stopped.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

use super::lock;

/// Times the same news goes in before it waits.
pub(super) const MAX_SENDS: u32 = 3;
pub(super) const AGAIN_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy)]
struct Sends {
    count: u32,
    last: Instant,
}

/// By goal and news id.
#[derive(Default)]
pub(super) struct Guard {
    sent: Mutex<HashMap<String, HashMap<u64, Sends>>>,
    parked: Mutex<HashMap<String, HashSet<u64>>>,
    held: Mutex<HashSet<String>>,
}

impl Guard {
    /// Whether news `ids` may wake `goal`, which nothing runs.
    pub(super) fn wakes(&self, goal: &str, ids: &[u64], now: Instant) -> bool {
        let is_parked = lock(&self.parked)
            .get(goal)
            .is_some_and(|parked| ids.iter().all(|id| parked.contains(id)));
        !is_parked && self.allows(goal, ids, now)
    }

    /// `goal`'s account stopped with news `ids` not told: it waits for the account to run
    /// again, for other news, or for the person.
    pub(super) fn park(&self, goal: &str, ids: Vec<u64>) {
        lock(&self.parked).insert(goal.to_owned(), ids.into_iter().collect());
    }

    pub(super) fn unpark(&self, goal: &str) {
        lock(&self.parked).remove(goal);
    }

    /// The person stopped `goal`; false when its news waited already.
    pub(super) fn hold(&self, goal: &str) -> bool {
        lock(&self.held).insert(goal.to_owned())
    }

    /// False when nothing was held.
    pub(super) fn release(&self, goal: &str) -> bool {
        lock(&self.held).remove(goal)
    }

    pub(super) fn is_held(&self, goal: &str) -> bool {
        lock(&self.held).contains(goal)
    }

    /// Whether news `ids` may go into `goal`'s conversation now.
    pub(super) fn allows(&self, goal: &str, ids: &[u64], now: Instant) -> bool {
        let sent = lock(&self.sent);
        let Some(sent) = sent.get(goal) else {
            return true;
        };
        ids.iter().any(|id| {
            sent.get(id).is_none_or(|sends| {
                sends.count < MAX_SENDS || now.saturating_duration_since(sends.last) >= AGAIN_AFTER
            })
        })
    }

    pub(super) fn sent(&self, goal: &str, ids: &[u64], now: Instant) {
        self.unpark(goal);
        let mut sent = lock(&self.sent);
        let sent = sent.entry(goal.to_owned()).or_default();
        sent.retain(|id, _| ids.contains(id));
        for id in ids {
            let sends = sent.entry(*id).or_insert(Sends {
                count: 0,
                last: now,
            });
            sends.count += 1;
            sends.last = now;
        }
    }

    /// News `ids` came back out before anything read it: that time does not count.
    pub(super) fn came_back(&self, goal: &str, ids: &[u64]) {
        let mut sent = lock(&self.sent);
        let Some(sent) = sent.get_mut(goal) else {
            return;
        };
        for id in ids {
            if let Some(sends) = sent.get_mut(id) {
                sends.count = sends.count.saturating_sub(1);
            }
        }
    }

    /// The person said something, or opened the goal.
    pub(super) fn reset(&self, goal: &str) {
        self.unpark(goal);
        lock(&self.sent).remove(goal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_news_goes_in_a_few_times_then_now_and_then() {
        let guard = Guard::default();
        let start = Instant::now();
        for _ in 0..MAX_SENDS {
            assert!(guard.allows("oabc12", &[1, 2], start));
            guard.sent("oabc12", &[1, 2], start);
        }
        assert!(!guard.allows("oabc12", &[1, 2], start));
        assert!(guard.allows("oxyz99", &[1, 2], start), "another goal's");
        assert!(
            guard.allows("oabc12", &[1, 2, 3], start),
            "what is new goes in at once"
        );
        assert!(guard.allows("oabc12", &[1, 2], start + AGAIN_AFTER));
        guard.reset("oabc12");
        assert!(
            guard.allows("oabc12", &[1, 2], start),
            "the person is there"
        );
    }

    #[test]
    fn news_that_came_back_out_did_not_go_in() {
        let guard = Guard::default();
        let now = Instant::now();
        for _ in 0..=MAX_SENDS {
            assert!(guard.allows("oabc12", &[1, 2], now));
            guard.sent("oabc12", &[1, 2], now);
            guard.came_back("oabc12", &[1, 2]);
        }
        for _ in 0..MAX_SENDS {
            guard.sent("oabc12", &[1, 2], now);
        }
        guard.came_back("oabc12", &[2]);
        assert!(!guard.allows("oabc12", &[1], now), "that one was told");
        assert!(guard.allows("oabc12", &[1, 2], now));
        guard.came_back("oxyz99", &[1]);
    }

    #[test]
    fn news_its_account_stopped_with_does_not_wake_a_goal() {
        let guard = Guard::default();
        let now = Instant::now();
        assert!(guard.wakes("oabc12", &[1], now));
        guard.park("oabc12", vec![1]);
        assert!(!guard.wakes("oabc12", &[1], now));
        assert!(guard.wakes("oabc12", &[1, 2], now), "other news does");
        guard.unpark("oabc12");
        assert!(guard.wakes("oabc12", &[1], now), "its account runs again");
        guard.park("oabc12", vec![1]);
        guard.reset("oabc12");
        assert!(guard.wakes("oabc12", &[1], now), "the person opened it");
    }
}
