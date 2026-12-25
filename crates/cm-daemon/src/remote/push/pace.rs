//! How often the computer pushes, below the server's own limits (remote.md, 通知): one
//! notification a conversation a phone every 30 seconds, what changes meanwhile folded into
//! the last one; 300 a phone a day; 50 a minute for the whole computer. What waits for the
//! computer's minute goes once there is room; what is over a phone's day is no notification any
//! more ([`Throttle::take_dropped`]). What is another matter than the last one may be let go
//! before its 30 seconds are over ([`Throttle::let_go`]), within the other two.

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
/// What waits for the same phone and key goes first, this much earlier.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

pub(crate) struct Throttle<K, P> {
    last: HashMap<(PhoneId, K), Instant>,
    held: HashMap<(PhoneId, K), P>,
    days: HashMap<PhoneId, VecDeque<Instant>>,
    minute: VecDeque<Instant>,
    /// Over a phone's day, until they are taken out.
    dropped: Vec<(PhoneId, K, P)>,
}

impl<K: Clone + Eq + Hash + Ord, P> Default for Throttle<K, P> {
    fn default() -> Self {
        Self {
            last: HashMap::new(),
            held: HashMap::new(),
            days: HashMap::new(),
            minute: VecDeque::new(),
            dropped: Vec::new(),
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

    /// When to look again; at once while something was dropped.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        if !self.dropped.is_empty() {
            return Some(Instant::now());
        }
        self.held
            .keys()
            .map(|slot| self.ready_at(slot).unwrap_or_else(Instant::now))
            .min()
    }

    /// When one for `slot` may go, unless nothing holds it back.
    fn ready_at(&self, slot: &(PhoneId, K)) -> Option<Instant> {
        let after_last = self.last.get(slot).map(|at| *at + SAME_CONVERSATION);
        [after_last, self.room_at()].into_iter().flatten().max()
    }

    /// When the computer's minute has room again, unless it does.
    fn room_at(&self) -> Option<Instant> {
        let is_full = self.minute.len() >= PER_COMPUTER_MINUTE;
        let first = self.minute.front().filter(|_| is_full);
        first.map(|at| *at + MINUTE)
    }

    /// When to look again whether one for `phone` and `key` may go; `None` where it may now, and
    /// nothing else waits there to go first.
    pub(crate) fn not_before(&self, phone: PhoneId, key: &K, now: Instant) -> Option<Instant> {
        let slot = (phone, key.clone());
        if !self.held.contains_key(&slot) && self.is_ready(&slot, now) {
            return None;
        }
        let at = self.ready_at(&slot).map_or(now, |at| at.max(now));
        Some(at + LOOK_AGAIN)
    }

    /// The same of one that goes again ([`Self::goes_again`]), which does not wait for the thirty
    /// seconds after itself.
    pub(crate) fn not_again_before(
        &self,
        phone: PhoneId,
        key: &K,
        now: Instant,
    ) -> Option<Instant> {
        if self.held(phone, key).is_some() {
            return self.not_before(phone, key, now);
        }
        let room = self.room_at().filter(|_| !self.has_room(now))?;
        Some(room.max(now) + LOOK_AGAIN)
    }

    /// One for `phone` and `key` goes again that the server did not take, and that was counted
    /// into its day as it first went.
    pub(crate) fn goes_again(&mut self, phone: PhoneId, key: K, now: Instant) {
        prune(&mut self.minute, MINUTE, now);
        self.minute.push_back(now);
        self.last.insert((phone, key), now);
    }

    /// What waits for `phone` and `key`.
    pub(crate) fn held(&self, phone: PhoneId, key: &K) -> Option<&P> {
        self.held.get(&(phone, key.clone()))
    }

    /// All that waits, and for which phone.
    pub(crate) fn all_held(&self) -> impl Iterator<Item = (PhoneId, &P)> {
        self.held.iter().map(|((phone, _), push)| (*phone, push))
    }

    /// Whether what comes for `phone` and `key` now waits, as something just went there.
    fn is_held_back(&self, phone: PhoneId, key: &K, now: Instant) -> bool {
        self.last
            .get(&(phone, key.clone()))
            .is_some_and(|at| now.saturating_duration_since(*at) < SAME_CONVERSATION)
    }

    /// Takes out what waits for `phone` and `key`, to go although something just went there. It
    /// goes on waiting while the computer had its minute.
    pub(crate) fn let_go(&mut self, phone: PhoneId, key: &K, now: Instant) -> Option<P> {
        if !self.has_room(now) {
            return None;
        }
        let slot = (phone, key.clone());
        let push = self.held.remove(&slot)?;
        self.take(slot, push, now)
    }

    /// Whatever waited for `phone` is dropped, as when it was removed.
    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.held.retain(|(held, _), _| *held != phone);
        self.dropped.retain(|(dropped, ..)| *dropped != phone);
        self.last.retain(|(held, _), _| *held != phone);
        self.days.remove(&phone);
    }

    /// Whatever waits for `phone` and `key` is dropped.
    pub(crate) fn drop_held(&mut self, phone: PhoneId, key: &K) -> Option<P> {
        self.held.remove(&(phone, key.clone()))
    }

    /// What was over a phone's day since the last time.
    pub(crate) fn take_dropped(&mut self) -> Vec<(PhoneId, K, P)> {
        std::mem::take(&mut self.dropped)
    }

    /// `phone` is told otherwise of what was dropped for `key`, which counts neither into its
    /// day nor into the minute: what comes next there waits as ever.
    pub(crate) fn told_otherwise(&mut self, phone: PhoneId, key: K, now: Instant) {
        self.last.insert((phone, key), now);
    }

    fn is_ready(&self, (phone, key): &(PhoneId, K), now: Instant) -> bool {
        !self.is_held_back(*phone, key, now) && self.has_room(now)
    }

    fn has_room(&self, now: Instant) -> bool {
        let minute = self
            .minute
            .iter()
            .filter(|at| now.saturating_duration_since(**at) < MINUTE)
            .count();
        minute < PER_COMPUTER_MINUTE
    }

    fn take(&mut self, slot: (PhoneId, K), push: P, now: Instant) -> Option<P> {
        prune(&mut self.minute, MINUTE, now);
        let day = self.days.entry(slot.0).or_default();
        prune(day, DAY, now);
        if day.len() >= PER_PHONE_DAY {
            self.dropped.push((slot.0, slot.1, push));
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
    fn what_is_let_go_spares_only_its_own_thirty_seconds() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        assert_eq!(throttle.let_go(phone(1), &0, start), None, "nothing waits");
        assert_eq!(throttle.offer(phone(1), 0, 1, start), Some(1));
        let soon = start + Duration::from_secs(1);
        assert_eq!(throttle.offer(phone(1), 0, 2, soon), None);
        assert_eq!(throttle.held(phone(1), &0), Some(&2));
        assert_eq!(throttle.let_go(phone(1), &0, soon), Some(2));
        assert_eq!(throttle.offer(phone(1), 0, 3, soon), None);
        assert_eq!(
            throttle.next_deadline(),
            Some(soon + SAME_CONVERSATION),
            "the thirty seconds count from the one that was let go"
        );

        // It counts into the computer's minute, which it does not get past.
        let sent = (1..60u32)
            .filter(|key| throttle.offer(phone(1), *key, *key, soon).is_some())
            .count();
        assert_eq!(sent, PER_COMPUTER_MINUTE - 2);
        assert_eq!(throttle.let_go(phone(1), &0, soon), None);
        assert_eq!(throttle.held(phone(1), &0), Some(&3), "it goes on waiting");
        assert_eq!(throttle.let_go(phone(1), &0, soon + MINUTE), Some(3));
    }

    #[test]
    fn a_phone_that_had_its_day_gets_nothing_let_go_either() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        let mut now = start;
        for key in 0..u32::try_from(PER_PHONE_DAY).unwrap() {
            now = start + Duration::from_secs(u64::from(key) * 60);
            assert!(throttle.offer(phone(1), key, key, now).is_some());
        }
        let last = u32::try_from(PER_PHONE_DAY).unwrap() - 1;
        assert_eq!(throttle.offer(phone(1), last, 7, now), None);
        assert_eq!(throttle.let_go(phone(1), &last, now), None);
        assert_eq!(throttle.held(phone(1), &last), None);
        assert_eq!(throttle.take_dropped(), [(phone(1), last, 7)]);
        assert_eq!(throttle.next_deadline(), None);
    }

    #[test]
    fn what_was_dropped_is_looked_at_at_once_and_what_comes_next_waits_as_ever() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        let mut now = start;
        for key in 0..u32::try_from(PER_PHONE_DAY).unwrap() {
            now = start + Duration::from_secs(u64::from(key) * 60);
            assert!(throttle.offer(phone(1), key, key, now).is_some());
        }
        assert_eq!(throttle.offer(phone(1), 9000, 1, now), None);
        assert_eq!(throttle.offer(phone(2), 9000, 1, now), Some(1));
        assert!(throttle.next_deadline().is_some());
        assert_eq!(throttle.take_dropped(), [(phone(1), 9000, 1)]);
        assert_eq!(throttle.next_deadline(), None);

        throttle.told_otherwise(phone(1), 9000, now);
        assert_eq!(throttle.offer(phone(1), 9000, 2, now), None);
        assert!(throttle.take_dropped().is_empty(), "it waits");
        assert_eq!(throttle.next_deadline(), Some(now + SAME_CONVERSATION));
        assert!(throttle.due(now + SAME_CONVERSATION).is_empty());
        assert_eq!(throttle.take_dropped(), [(phone(1), 9000, 2)]);

        assert_eq!(throttle.offer(phone(1), 9001, 3, now), None);
        throttle.forget(phone(1));
        assert!(throttle.take_dropped().is_empty());
    }

    #[test]
    fn what_goes_again_counts_into_the_minute_and_not_the_day() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        assert_eq!(throttle.not_before(phone(1), &0, start), None);
        assert_eq!(throttle.offer(phone(1), 0, 1, start), Some(1));
        let soon = start + Duration::from_secs(1);
        assert_eq!(
            throttle.not_before(phone(1), &0, soon),
            Some(start + SAME_CONVERSATION + LOOK_AGAIN)
        );
        assert_eq!(throttle.offer(phone(1), 0, 2, soon), None);
        let ready = start + SAME_CONVERSATION;
        assert_eq!(
            throttle.not_before(phone(1), &0, ready),
            Some(ready + LOOK_AGAIN),
            "what waits there goes first"
        );
        assert_eq!(throttle.due(ready).len(), 1);

        let mut now = ready;
        for _ in 0..2 * PER_PHONE_DAY {
            now += SAME_CONVERSATION;
            assert_eq!(throttle.not_before(phone(1), &0, now), None);
            throttle.goes_again(phone(1), 0, now);
        }
        assert!(throttle.offer(phone(1), 1, 1, now).is_some());
        for key in 2..60 {
            throttle.goes_again(phone(1), key, now);
        }
        assert_eq!(throttle.offer(phone(1), 60, 1, now), None);
        assert!(throttle.not_before(phone(1), &61, now).is_some());
        assert!(throttle.not_before(phone(1), &61, now + MINUTE).is_none());
    }

    #[test]
    fn what_goes_again_waits_for_room_and_for_what_waits_there_and_not_for_itself() {
        let start = Instant::now();
        let mut throttle = Throttle::<u32, u32>::default();
        assert_eq!(throttle.offer(phone(1), 0, 1, start), Some(1));
        let soon = start + Duration::from_secs(1);
        assert_eq!(throttle.not_again_before(phone(1), &0, soon), None);
        throttle.goes_again(phone(1), 0, soon);
        assert_eq!(throttle.not_again_before(phone(1), &0, soon), None);
        assert_eq!(throttle.offer(phone(1), 0, 2, soon), None);
        assert_eq!(
            throttle.not_again_before(phone(1), &0, soon),
            Some(soon + SAME_CONVERSATION + LOOK_AGAIN)
        );
        assert_eq!(throttle.drop_held(phone(1), &0), Some(2));

        for key in 1..u32::try_from(PER_COMPUTER_MINUTE).unwrap() - 1 {
            assert!(throttle.offer(phone(1), key, key, soon).is_some());
        }
        let later = start + MINUTE;
        assert_eq!(
            throttle.not_again_before(phone(1), &0, soon),
            Some(later + LOOK_AGAIN)
        );
        assert_eq!(throttle.not_again_before(phone(1), &0, later), None);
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
        assert_eq!(throttle.take_dropped().len(), 100);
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
