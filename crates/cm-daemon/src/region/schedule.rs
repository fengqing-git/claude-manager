//! When each proxy is asked again where it exits. Works on times alone and does nothing itself.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_model::ProxyId;
use tokio::time::Instant;

use crate::options::RegionTiming;

/// How a look at a proxy ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Its exit is known, as exactly as it can be.
    Known,
    /// Nothing is known, or only the country: worth asking again soon.
    Lacking,
    /// Not worth it until someone asks for it, such as when no account that runs follows it.
    Unwanted,
}

/// A look at one proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Look {
    pub(super) proxy: ProxyId,
    /// How old an answer may be; `None` asks anew.
    pub(super) age: Option<Duration>,
    /// Someone wants to know, so it is worth it even when no account runs.
    pub(super) is_asked: bool,
}

#[derive(Debug, Default)]
struct Watched {
    next: Option<(Instant, Look)>,
    is_looking: bool,
    /// Looks in a row that left something to ask for.
    lacking: usize,
}

pub(super) struct Schedule {
    timing: RegionTiming,
    proxies: BTreeMap<ProxyId, Watched>,
}

impl Schedule {
    pub(super) fn new(timing: RegionTiming) -> Self {
        Self {
            timing,
            proxies: BTreeMap::new(),
        }
    }

    /// Someone wants to know now. The waits after failures start from the beginning.
    pub(super) fn ask(&mut self, proxy: ProxyId, age: Option<Duration>, now: Instant) {
        let watched = self.proxies.entry(proxy).or_default();
        watched.lacking = 0;
        let age = match watched.next {
            // The stricter wish of those that wait counts.
            Some((at, look)) if at <= now => look.age.and_then(|old| age.map(|new| old.min(new))),
            _ => age,
        };
        let look = Look {
            proxy,
            age,
            is_asked: true,
        };
        watched.next = Some((now, look));
    }

    /// When the next look is due; `None` when nothing is to come.
    pub(super) fn next(&self) -> Option<Instant> {
        self.proxies
            .values()
            .filter(|watched| !watched.is_looking)
            .filter_map(|watched| watched.next.map(|(at, _)| at))
            .min()
    }

    /// The looks to take now. There is no other at the same proxy until [`Self::ended`].
    pub(super) fn take_due(&mut self, now: Instant) -> Vec<Look> {
        self.proxies
            .values_mut()
            .filter(|watched| !watched.is_looking)
            .filter_map(|watched| {
                let (_, look) = watched.next.take_if(|(at, _)| *at <= now)?;
                watched.is_looking = true;
                Some(look)
            })
            .collect()
    }

    pub(super) fn ended(&mut self, proxy: ProxyId, outcome: Outcome, now: Instant) {
        let Some(watched) = self.proxies.get_mut(&proxy) else {
            return;
        };
        watched.is_looking = false;
        if watched.next.is_some() {
            // Asked for again meanwhile.
            return;
        }
        let wait = match outcome {
            Outcome::Unwanted => {
                self.proxies.remove(&proxy);
                return;
            }
            Outcome::Known => {
                watched.lacking = 0;
                self.timing.interval
            }
            Outcome::Lacking => {
                let wait = self.timing.retries.get(watched.lacking).copied();
                watched.lacking += 1;
                wait.unwrap_or(self.timing.interval)
            }
        };
        let look = Look {
            proxy,
            age: None,
            is_asked: false,
        };
        watched.next = Some((now + wait, look));
    }

    pub(super) fn forget(&mut self, proxy: ProxyId) {
        self.proxies.remove(&proxy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn schedule() -> (Schedule, ProxyId, Instant) {
        (
            Schedule::new(RegionTiming::default()),
            ProxyId::generate(),
            Instant::now(),
        )
    }

    /// Looks when it is due, ends with `outcome`, and says how long the wait is after that.
    fn wait_after(
        schedule: &mut Schedule,
        proxy: ProxyId,
        outcome: Outcome,
    ) -> (Instant, Duration) {
        let now = schedule.next().unwrap();
        assert_eq!(schedule.take_due(now).len(), 1);
        schedule.ended(proxy, outcome, now);
        let next = schedule.next().unwrap();
        (next, next - now)
    }

    #[test]
    fn a_proxy_is_asked_every_five_minutes_and_sooner_after_failures() {
        let (mut schedule, proxy, now) = schedule();
        assert_eq!(schedule.next(), None);
        schedule.ask(proxy, None, now);
        assert_eq!(schedule.next(), Some(now));
        for seconds in [2, 5, 10, 30, 60, 300, 300] {
            let (_, wait) = wait_after(&mut schedule, proxy, Outcome::Lacking);
            assert_eq!(wait, seconds * SECOND);
        }
        let (_, wait) = wait_after(&mut schedule, proxy, Outcome::Known);
        assert_eq!(wait, 300 * SECOND);
        let (_, wait) = wait_after(&mut schedule, proxy, Outcome::Lacking);
        assert_eq!(wait, 2 * SECOND, "the waits start again after an answer");
    }

    #[test]
    fn a_proxy_is_never_asked_twice_at_once() {
        let (mut schedule, proxy, now) = schedule();
        let other = ProxyId::generate();
        schedule.ask(proxy, Some(SECOND), now);
        schedule.ask(proxy, None, now);
        schedule.ask(other, Some(SECOND), now);
        let mut due = schedule.take_due(now);
        due.sort_by_key(|look| look.proxy == other);
        let ages: Vec<_> = due.iter().map(|look| (look.proxy, look.age)).collect();
        assert_eq!(ages, [(proxy, None), (other, Some(SECOND))]);
        assert_eq!(schedule.take_due(now), []);

        // Asked for while the answer is on its way: once more after it, at once.
        schedule.ask(proxy, None, now + SECOND);
        assert_eq!(schedule.next(), None);
        schedule.ended(proxy, Outcome::Known, now + 2 * SECOND);
        assert_eq!(schedule.next(), Some(now + SECOND));
        assert_eq!(schedule.take_due(now + 2 * SECOND).len(), 1);
    }

    #[test]
    fn only_a_look_someone_asked_for_is_worth_it_for_accounts_that_do_not_run() {
        let (mut schedule, proxy, now) = schedule();
        schedule.ask(proxy, None, now);
        assert!(schedule.take_due(now)[0].is_asked);
        schedule.ended(proxy, Outcome::Known, now);
        let routine = now + 300 * SECOND;
        assert!(!schedule.take_due(routine)[0].is_asked);
    }

    #[test]
    fn a_proxy_nobody_follows_is_left_alone() {
        let (mut schedule, proxy, now) = schedule();
        schedule.ask(proxy, None, now);
        schedule.take_due(now);
        schedule.ended(proxy, Outcome::Unwanted, now);
        assert_eq!(schedule.next(), None);

        schedule.ask(proxy, None, now);
        schedule.take_due(now);
        schedule.forget(proxy);
        schedule.ended(proxy, Outcome::Known, now);
        assert_eq!(schedule.next(), None);
    }
}
