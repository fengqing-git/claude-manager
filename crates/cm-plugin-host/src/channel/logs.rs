//! The plugin's log lines, at the rate the daemon keeps: on average 50 a second, at most 200 in
//! a row, 8 KiB each. What is over is dropped and counted; the count goes out in a line of its
//! own, at most once a second and within the same rate.

use std::time::{Duration, Instant};

const PER_SECOND: f64 = 50.0;
const BURST: f64 = 200.0;
/// How often dropped lines are reported, at most.
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// The longest line, in bytes.
pub(crate) const MAX_LINE: usize = 8 * 1024;

#[derive(Debug)]
pub(crate) struct Logs {
    tokens: f64,
    last: Instant,
    dropped: u64,
    reported: Option<Instant>,
}

impl Logs {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            tokens: BURST,
            last: now,
            dropped: 0,
            reported: None,
        }
    }

    fn refill(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * PER_SECOND).min(BURST);
    }

    fn take(&mut self) -> bool {
        let available = self.tokens >= 1.0;
        if available {
            self.tokens -= 1.0;
        }
        available
    }

    /// How many lines were dropped since the last report, when a report is due and the rate
    /// allows a line for it.
    pub(crate) fn report(&mut self, now: Instant) -> Option<u64> {
        self.refill(now);
        let due = self.dropped > 0
            && self
                .reported
                .is_none_or(|at| now.saturating_duration_since(at) >= REPORT_EVERY);
        if !due || !self.take() {
            return None;
        }
        self.reported = Some(now);
        Some(std::mem::take(&mut self.dropped))
    }

    /// Whether a line goes out; one that does not is counted for the next report.
    pub(crate) fn admit(&mut self, now: Instant) -> bool {
        self.refill(now);
        let admitted = self.take();
        if !admitted {
            self.dropped += 1;
        }
        admitted
    }
}

/// `message` cut to [`MAX_LINE`] bytes at a character boundary.
pub(crate) fn truncate(message: &str) -> &str {
    if message.len() <= MAX_LINE {
        return message;
    }
    let mut end = MAX_LINE;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    &message[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_passes_then_lines_are_counted_and_reported() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut logs = Logs::new(start);
        for _ in 0..200 {
            assert_eq!(logs.report(start), None);
            assert!(logs.admit(start));
        }
        assert!(!logs.admit(start));
        assert!(!logs.admit(start));
        assert_eq!(logs.report(start), None, "no room for the report yet");
        assert_eq!(
            logs.report(at(25)),
            Some(2),
            "the report takes a line's place"
        );
        assert!(!logs.admit(at(25)));
        assert_eq!(logs.report(at(65)), None, "once a second");
        assert!(logs.admit(at(65)));
        assert!(logs.admit(at(65)));
        assert!(!logs.admit(at(65)));
        assert_eq!(logs.report(at(1030)), Some(2), "also when no line comes");
        assert_eq!(logs.report(at(2100)), None);
    }

    #[test]
    fn a_flood_that_goes_on_gets_its_lines_through_and_a_report_each_second() {
        let start = Instant::now();
        let mut logs = Logs::new(start);
        let (mut lines, mut reports) = (0, 0);
        for ms in 0..10_000 {
            let now = start + Duration::from_millis(ms);
            for _ in 0..10 {
                reports += usize::from(logs.report(now).is_some());
                lines += usize::from(logs.admit(now));
            }
        }
        assert_eq!(reports, 10);
        assert!((680..=700).contains(&lines), "{lines} lines");
    }

    #[test]
    fn long_lines_are_cut_between_characters() {
        let long = "字".repeat(MAX_LINE);
        let cut = truncate(&long);
        assert!(cut.len() <= MAX_LINE && cut.len() > MAX_LINE - 3);
        assert!(cut.chars().all(|character| character == '字'));
        assert_eq!(truncate("short"), "short");
    }
}
