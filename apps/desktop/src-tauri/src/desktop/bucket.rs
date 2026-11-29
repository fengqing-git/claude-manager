//! A token bucket: a burst of something in a row, then one more after each interval.

use std::time::Duration;

use tokio::time::Instant;

#[derive(Debug, Clone)]
pub(super) struct Bucket {
    available: u32,
    burst: u32,
    refill: Duration,
    refilled_at: Option<Instant>,
}

impl Bucket {
    pub(super) const fn new(burst: u32, refill: Duration) -> Self {
        Self {
            available: burst,
            burst,
            refill,
            refilled_at: None,
        }
    }

    /// Takes one if there is one.
    pub(super) fn take(&mut self, now: Instant) -> bool {
        self.top_up(now);
        if self.available == 0 {
            return false;
        }
        self.available -= 1;
        true
    }

    /// When the next one is there: now, or once the interval passed.
    pub(super) fn next_at(&mut self, now: Instant) -> Instant {
        self.top_up(now);
        match self.refilled_at {
            Some(since) if self.available == 0 => since + self.refill,
            _ => now,
        }
    }

    fn top_up(&mut self, now: Instant) {
        let since = *self.refilled_at.get_or_insert(now);
        let elapsed = now.saturating_duration_since(since).as_nanos() / self.refill.as_nanos();
        let earned = u32::try_from(elapsed).unwrap_or(u32::MAX);
        if earned > 0 {
            self.available = self.available.saturating_add(earned).min(self.burst);
            // A full bucket banks nothing; otherwise the part of an interval already waited counts.
            self.refilled_at = Some(if self.available == self.burst {
                now
            } else {
                since + self.refill * earned
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn allows_a_burst_then_one_per_interval() {
        let refill = Duration::from_millis(100);
        let mut bucket = Bucket::new(2, refill);
        assert!(bucket.take(Instant::now()));
        assert!(bucket.take(Instant::now()));
        assert!(!bucket.take(Instant::now()));
        assert_eq!(bucket.next_at(Instant::now()), Instant::now() + refill);
        tokio::time::advance(refill).await;
        assert_eq!(bucket.next_at(Instant::now()), Instant::now());
        assert!(bucket.take(Instant::now()));
        assert!(!bucket.take(Instant::now()));
    }
}
