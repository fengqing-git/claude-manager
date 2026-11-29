//! Durations counted in buckets a sixteenth of an octave wide (at most 3 % from the middle),
//! so a window's percentiles cost a fixed 2 KiB however many frames it shows.

use std::time::Duration;

const SUB_BITS: u32 = 4;
/// Values below this many microseconds have a bucket each.
const EXACT: u64 = 1 << SUB_BITS;
const BUCKETS: usize = 512;

#[derive(Debug, Clone)]
pub(super) struct Histogram {
    counts: [u32; BUCKETS],
    total: u32,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: [0; BUCKETS],
            total: 0,
        }
    }
}

impl Histogram {
    pub(super) fn record(&mut self, value: Duration) {
        let micros = u64::try_from(value.as_micros()).unwrap_or(u64::MAX);
        let slot = &mut self.counts[bucket(micros)];
        *slot = slot.saturating_add(1);
        self.total = self.total.saturating_add(1);
    }

    pub(super) fn count(&self) -> u32 {
        self.total
    }

    /// The value below which `quantile` of the samples fall, as the middle of its bucket.
    pub(super) fn quantile(&self, quantile: f64) -> Option<Duration> {
        if self.total == 0 {
            return None;
        }
        let rank = (quantile.clamp(0.0, 1.0) * f64::from(self.total))
            .ceil()
            .max(1.0);
        let mut seen = 0u64;
        for (index, count) in self.counts.iter().enumerate() {
            seen += u64::from(*count);
            if seen as f64 >= rank {
                return Some(Duration::from_micros(middle(index)));
            }
        }
        Some(Duration::from_micros(middle(BUCKETS - 1)))
    }
}

fn bucket(micros: u64) -> usize {
    if micros < EXACT {
        return micros as usize;
    }
    let octave = 63 - micros.leading_zeros();
    let sub = (micros >> (octave - SUB_BITS)) & (EXACT - 1);
    let index = EXACT + u64::from(octave - SUB_BITS) * EXACT + sub;
    (index as usize).min(BUCKETS - 1)
}

/// The middle of a bucket, in microseconds.
fn middle(index: usize) -> u64 {
    let index = index as u64;
    if index < EXACT {
        return index;
    }
    let shift = (index - EXACT) / EXACT;
    let sub = (index - EXACT) % EXACT;
    let lower = (EXACT + sub) << shift;
    lower + ((1u64 << shift) >> 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(micros: &[u64]) -> Histogram {
        let mut histogram = Histogram::default();
        for value in micros {
            histogram.record(Duration::from_micros(*value));
        }
        histogram
    }

    fn quantile_us(histogram: &Histogram, quantile: f64) -> u64 {
        histogram.quantile(quantile).unwrap().as_micros() as u64
    }

    #[test]
    fn has_no_percentiles_without_samples() {
        assert_eq!(Histogram::default().quantile(0.5), None);
    }

    #[test]
    fn keeps_small_values_exact() {
        let histogram = of(&[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(quantile_us(&histogram, 0.0), 0);
        assert_eq!(quantile_us(&histogram, 0.5), 3);
        assert_eq!(quantile_us(&histogram, 1.0), 7);
    }

    #[test]
    fn puts_every_value_in_a_bucket_that_contains_it() {
        for micros in [
            8u64, 9, 15, 16, 17, 100, 999, 16_667, 33_334, 1_000_000, 90_000_000,
        ] {
            let index = bucket(micros);
            let shift = index.saturating_sub(EXACT as usize) as u64 / EXACT;
            let half = (1u64 << shift) >> 1;
            let lower = middle(index) - half;
            assert!(
                lower <= micros && micros < lower + (1 << shift),
                "{micros} µs fell into bucket {index} starting at {lower}"
            );
        }
    }

    #[test]
    fn reads_percentiles_within_the_bucket_width() {
        // 1 to 100 ms in steps of 1 ms.
        let values: Vec<u64> = (1..=100).map(|ms| ms * 1000).collect();
        let histogram = of(&values);
        for (quantile, expected) in [(0.5, 50_000.0), (0.95, 95_000.0), (0.99, 99_000.0)] {
            let read = quantile_us(&histogram, quantile) as f64;
            assert!(
                (read - expected).abs() / expected < 0.07,
                "p{} read {read} µs, expected about {expected}",
                quantile * 100.0
            );
        }
        assert_eq!(histogram.count(), 100);
    }

    #[test]
    fn takes_the_upper_sample_for_a_rank_between_two() {
        let histogram = of(&[1, 5]);
        assert_eq!(quantile_us(&histogram, 0.5), 1);
        assert_eq!(quantile_us(&histogram, 0.51), 5);
    }

    #[test]
    fn clamps_values_beyond_the_last_bucket() {
        let histogram = of(&[u64::MAX / 2]);
        assert_eq!(quantile_us(&histogram, 0.5), middle(BUCKETS - 1));
    }
}
