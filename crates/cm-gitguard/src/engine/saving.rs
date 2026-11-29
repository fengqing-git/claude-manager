//! Writing a folder's record out. A record that cannot be written is logged once, and again
//! only when the cause changes or it is written again; retries wait longer each time, so a
//! lasting failure neither fills the log nor touches the disk every second.

use std::time::{Duration, Instant};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LONGEST_RETRY: Duration = Duration::from_secs(5 * 60);

/// The last failed attempt to write a folder's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SaveFailure {
    cause: String,
    attempts: u32,
    retry_at: Instant,
}

/// What a failed attempt should leave in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notice {
    /// The first failure, or one with another cause than the last.
    Warn,
    /// The same failure again.
    Quiet,
}

impl SaveFailure {
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        now >= self.retry_at
    }

    pub(crate) fn attempts(&self) -> u32 {
        self.attempts
    }
}

/// Records a failed attempt after `previous` and says whether to warn about it.
pub(crate) fn failed(
    previous: Option<&SaveFailure>,
    cause: String,
    now: Instant,
) -> (SaveFailure, Notice) {
    let attempts = previous
        .map_or(0, |failure| failure.attempts)
        .saturating_add(1);
    let notice = match previous {
        Some(failure) if failure.cause == cause => Notice::Quiet,
        _ => Notice::Warn,
    };
    let failure = SaveFailure {
        cause,
        attempts,
        retry_at: now + retry_delay(attempts),
    };
    (failure, notice)
}

/// 1 s after the first failure, doubling up to five minutes.
fn retry_delay(attempts: u32) -> Duration {
    let doublings = attempts.saturating_sub(1).min(16);
    FIRST_RETRY
        .saturating_mul(1 << doublings)
        .min(LONGEST_RETRY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_on_the_first_failure_and_when_the_cause_changes_only() {
        let now = Instant::now();
        let (first, notice) = failed(None, "denied".to_owned(), now);
        assert_eq!(notice, Notice::Warn);
        assert_eq!(first.attempts(), 1);
        let (second, notice) = failed(Some(&first), "denied".to_owned(), now);
        assert_eq!(notice, Notice::Quiet);
        assert_eq!(second.attempts(), 2);
        let (third, notice) = failed(Some(&second), "disk full".to_owned(), now);
        assert_eq!(notice, Notice::Warn);
        assert_eq!(third.attempts(), 3);
    }

    #[test]
    fn retries_later_each_time_up_to_five_minutes() {
        let now = Instant::now();
        let mut previous: Option<SaveFailure> = None;
        let mut delays = Vec::new();
        for _ in 0..12 {
            let (failure, _) = failed(previous.as_ref(), "denied".to_owned(), now);
            assert!(!failure.is_due(now));
            delays.push(failure.retry_at - now);
            previous = Some(failure);
        }
        let seconds: Vec<u64> = delays.iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        let failure = previous.expect("failure");
        assert!(failure.is_due(now + LONGEST_RETRY));
        assert_eq!(retry_delay(u32::MAX), LONGEST_RETRY);
    }
}
