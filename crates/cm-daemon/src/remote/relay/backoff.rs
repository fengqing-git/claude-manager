//! When to try the relay again: exponential back-off from one second to thirty, with full
//! jitter, so that many computers cut off at once do not all come back at once.

use std::time::Duration;

const FIRST: Duration = Duration::from_secs(1);
const CAP: Duration = Duration::from_secs(30);
/// A connection that lasted this long counts as having worked: the next failure starts over.
pub(crate) const STABLE: Duration = Duration::from_secs(30);

/// A uniform pick from `0..=bound` milliseconds.
pub(crate) type Jitter = Box<dyn FnMut(u64) -> u64 + Send>;

pub(crate) struct Backoff {
    failures: u32,
    jitter: Jitter,
}

impl Backoff {
    pub(crate) fn new(jitter: Jitter) -> Self {
        Self {
            failures: 0,
            jitter,
        }
    }

    /// Picks from the operating system's random source.
    pub(crate) fn random() -> Self {
        Self::new(Box::new(random_up_to))
    }

    /// The wait before the next attempt, after one more failure.
    pub(crate) fn next_delay(&mut self) -> Duration {
        let ceiling = self.ceiling();
        self.failures = self.failures.saturating_add(1);
        let bound = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
        Duration::from_millis((self.jitter)(bound).min(bound))
    }

    /// The most the next delay can be.
    pub(crate) fn ceiling(&self) -> Duration {
        FIRST
            .checked_mul(2u32.saturating_pow(self.failures.min(16)))
            .map_or(CAP, |delay| delay.min(CAP))
    }

    pub(crate) fn reset(&mut self) {
        self.failures = 0;
    }

    pub(crate) fn failures(&self) -> u32 {
        self.failures
    }
}

/// A uniform pick from `0..=bound`; zero when the system has no random bytes to give, which only
/// makes the next try come sooner.
pub(crate) fn random_up_to(bound: u64) -> u64 {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        return 0;
    }
    match bound.checked_add(1) {
        Some(range) => u64::from_le_bytes(bytes) % range,
        None => u64::from_le_bytes(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ceiling_doubles_from_one_second_to_thirty() {
        let mut backoff = Backoff::new(Box::new(|bound| bound));
        let delays: Vec<u64> = (0..7).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
        for _ in 0..100 {
            assert_eq!(backoff.next_delay(), CAP);
        }
        backoff.reset();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_delay(), FIRST);
    }

    #[test]
    fn the_jitter_picks_anywhere_below_the_ceiling() {
        let mut backoff = Backoff::new(Box::new(|bound| bound / 2));
        assert_eq!(backoff.next_delay(), Duration::from_millis(500));
        let mut backoff = Backoff::new(Box::new(|_| u64::MAX));
        assert_eq!(backoff.next_delay(), FIRST);
        for _ in 0..1000 {
            assert!(random_up_to(10) <= 10);
        }
        assert_eq!(random_up_to(0), 0);
    }
}
