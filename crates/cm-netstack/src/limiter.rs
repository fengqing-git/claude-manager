use tokio::time::Instant;

/// Token bucket for unsolicited ICMP errors, refilled continuously.
#[derive(Debug)]
pub(crate) struct TokenBucket {
    rate_per_sec: f64,
    burst: f64,
    tokens: f64,
    refilled_at: Instant,
}

impl TokenBucket {
    pub(crate) fn new(rate_per_sec: u32, burst: u32, now: Instant) -> Self {
        Self {
            rate_per_sec: f64::from(rate_per_sec),
            burst: f64::from(burst),
            tokens: f64::from(burst),
            refilled_at: now,
        }
    }

    pub(crate) fn try_take(&mut self, now: Instant) -> bool {
        let elapsed = now
            .saturating_duration_since(self.refilled_at)
            .as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate_per_sec).min(self.burst);
        self.refilled_at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn allows_a_burst_then_the_steady_rate() {
        let start = Instant::now();
        let mut bucket = TokenBucket::new(100, 200, start);
        let burst = (0..500).filter(|_| bucket.try_take(start)).count();
        assert_eq!(burst, 200);

        let later = start + Duration::from_millis(500);
        let refilled = (0..500).filter(|_| bucket.try_take(later)).count();
        assert_eq!(refilled, 50);
    }

    #[test]
    fn never_exceeds_the_burst_after_a_long_idle() {
        let start = Instant::now();
        let mut bucket = TokenBucket::new(100, 200, start);
        let later = start + Duration::from_secs(3600);
        let taken = (0..1000).filter(|_| bucket.try_take(later)).count();
        assert_eq!(taken, 200);
    }
}
