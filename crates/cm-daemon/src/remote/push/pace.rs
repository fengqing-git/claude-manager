//! How often the computer pushes, below the server's own limits (remote.md, 通知): one
//! notification a conversation a phone every 30 seconds, what changes meanwhile folded into
//! the last one; 300 a phone a day; 50 a minute for the whole computer. What waits for the
//! computer's minute goes once there is room; what is over a phone's day is dropped.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::time::Duration;

use tokio::time::Instant;

use crate::remote::secrets::PhoneId;

pub(crate) const SAME_CONVERSATION: Duration = Duration::from_secs(30);
pub(crate) const PER_PHONE_DAY: usize = 300;
pub(crate) const PER_COMPUTER_MINUTE: usize = 50;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const MINUTE: Duration = Duration::from_secs(60);

pub(crate) struct Throttle<K, P> {
    last: HashMap<(PhoneId, K), Instant>,
    held: HashMap<(PhoneId, K), P>,
    days: HashMap<PhoneId, VecDeque<Instant>>,
    minute: VecDeque<Instant>,
    /// Over a phone's day since the last report.
    dropped: u32,
}

impl<K: Clone + Eq + Hash + Ord, P> Default for Throttle<K, P> {
    fn default() -> Self {
        Self {
            last: HashMap::new(),
            held: HashMap::new(),
            days: HashMap::new(),
            minute: VecDeque::new(),
            dropped: 0,
        }
    }
}

fn prune(times: &mut VecDeque<Instant>, window: Duration, now: Instant) {
    while times
        .front()
        .is_some_and(|at| now.saturating_duration_since(*at) >= window)
    {
        times.pop_front();
    }
}

impl<K: Clone + Eq + Hash + Ord, P> Throttle<K, P> {
    /// `push` if it may go now; otherwise it waits, in place of whatever waited for the same
    /// phone and key, or is dropped when the phone had its day.
    pub(crate) fn offer(&mut self, phone: PhoneId, key: K, push: P, now: Instant) -> Option<P> {
        let slot = (phone, key);
        if self.held.contains_key(&slot) || !self.is_ready(&slot, now) {
            self.held.insert(slot, push);
            return None;
        }
        self.take(slot, push, now)
    }

    /// What waited and may go now.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<(PhoneId, K, P)> {
        let mut ready: Vec<(PhoneId, K)> = self
            .held
            .keys()
            .filter(|slot| self.is_ready(slot, now))
            .cloned()
            .collect();
        ready.sort();
        let mut due = Vec::new();
        for slot in ready {
            if !self.is_ready(&slot, now) {
                continue;
            }
            let Some(push) = self.held.remove(&slot) else {
                continue;
            };
            let (phone, key) = slot.clone();
            if let Some(push) = self.take(slot, push, now) {
                due.push((phone, key, push));
            }
        }
        due
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let room = if self.minute.len() >= PER_COMPUTER_MINUTE {
            self.minute.front().map(|at| *at + MINUTE)
        } else {
            None
        };
        self.held
            .keys()
            .map(|slot| {
                let after_last = self.last.get(slot).map(|at| *at + SAME_CONVERSATION);
                [after_last, room].into_iter().flatten().max()
            })
            .map(|at| at.unwrap_or_else(Instant::now))
            .min()
    }

    /// Whatever waited for `phone` is dropped, as when it was removed.
    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.held.retain(|(held, _), _| *held != phone);
        self.last.retain(|(held, _), _| *held != phone);
        self.days.remove(&phone);
    }

    /// Whatever waits for `phone` and `key` is dropped.
    pub(crate) fn drop_held(&mut self, phone: PhoneId, key: &K) -> Option<P> {
        self.held.remove(&(phone, key.clone()))
    }

    pub(crate) fn take_dropped(&mut self) -> u32 {
        std::mem::take(&mut self.dropped)
    }

    fn is_ready(&self, slot: &(PhoneId, K), now: Instant) -> bool {
        let after_last = self
            .last
            .get(slot)
            .is_none_or(|at| now.saturating_duration_since(*at) >= SAME_CONVERSATION);
        let minute = self
            .minute
            .iter()
            .filter(|at| now.saturating_duration_since(**at) < MINUTE)
            .count();
        after_last && minute < PER_COMPUTER_MINUTE
    }

    fn take(&mut self, slot: (PhoneId, K), push: P, now: Instant) -> Option<P> {
        prune(&mut self.minute, MINUTE, now);
        let day = self.days.entry(slot.0).or_default();
        prune(day, DAY, now);
        if day.len() >= PER_PHONE_DAY {
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        day.push_back(now);
        self.minute.push_back(now);
        self.last.insert(slot, now);
        Some(push)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(byte: u8) -> PhoneId {
        PhoneId::from_bytes([byte; 16])
    }

    #[test]
    fn one_a_conversation_every_thirty_seconds_folding_what_came_between() {
        let start = Instant::now();
        let mut throttle = Throttle::<&str, u32>::default();
        assert_eq!(throttle.offer(phone(1), "a", 1, start), Some(1));
        let soon = start + Duration::from_secs(5);
        assert_eq!(throttle.offer(phone(1), "a", 2, soon), None);
        assert_eq!(throttle.offer(phone(1), "a", 3, soon), None);
        assert_eq!(throttle.offer(phone(1), "b", 9, soon), Some(9));
        assert_eq!(throttle.offer(phone(2), "a", 7, soon), Some(7));
        assert_eq!(throttle.next_deadline(), Some(start + SAME_CONVERSATION));
        assert!(throttle.due(start + Duration::from_secs(29)).is_empty());
        assert_eq!(
            throttle.due(start + SAME_CONVERSATION),
            vec![(phone(1), "a", 3)]
        );
        assert_eq!(throttle.next_deadline(), None);
    }

    #[test]
    fn three_hundred_a_phone_a_day() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        let mut sent = 0;
        for minute in 0..400u32 {
            let now = start + Duration::from_secs(u64::from(minute) * 60);
            if throttle.offer(phone(1), minute, minute, now).is_some() {
                sent += 1;
            }
        }
        assert_eq!(sent, PER_PHONE_DAY);
        assert_eq!(throttle.take_dropped(), 100);
        let tomorrow = start + DAY + Duration::from_secs(60);
        assert!(throttle.offer(phone(1), 9999, 1, tomorrow).is_some());
    }

    #[test]
    fn fifty_a_minute_for_the_computer_and_the_rest_waits_for_room() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        let sent = (0..60u32)
            .filter(|key| throttle.offer(phone(1), *key, *key, start).is_some())
            .count();
        assert_eq!(sent, PER_COMPUTER_MINUTE);
        assert_eq!(throttle.next_deadline(), Some(start + MINUTE));
        assert!(throttle.due(start + Duration::from_secs(59)).is_empty());
        assert_eq!(throttle.due(start + MINUTE).len(), 10);
    }
}
