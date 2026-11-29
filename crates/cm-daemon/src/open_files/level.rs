//! What each reading calls for. From 70 % in use the log names the programs holding the most;
//! from 85 % agents on this Mac start nothing new and the person hears about it, until the share
//! falls under 80 %. A peak lasts until the share falls under 65 %: within it the log repeats at
//! most every 10 minutes or when the share climbs another 5 points, and the person hears once.

use std::time::Duration;

use tokio::time::Instant;

use super::source::Reading;

/// The log names the programs holding the most from this share on.
pub(crate) const WARN_PERCENT: u64 = 70;
/// Agents on this Mac start nothing new from this share on.
pub(crate) const HOLD_PERCENT: u64 = 85;
/// ... until it falls under this one: a share hovering near the first does not flap.
pub(crate) const RELEASE_PERCENT: u64 = 80;
/// A peak is over under this share; the next climb is a new one.
pub(crate) const CALM_PERCENT: u64 = 65;
/// Within a peak, the log repeats at most this often...
const LOG_EVERY: Duration = Duration::from_secs(10 * 60);
/// ... unless the share climbed this many points since the last line.
const LOG_STEP_PERCENT: u64 = 5;

/// What one reading calls for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Step {
    /// A line in the log, with the programs holding the most.
    pub(super) log: bool,
    /// Tell the person: the first hold of this peak.
    pub(super) notify: bool,
    /// Agents are held back from now on (`Some(true)`), or no longer (`Some(false)`).
    pub(super) hold: Option<bool>,
    /// The peak is over.
    pub(super) calmed: bool,
}

#[derive(Debug, Default)]
pub(super) struct Watch {
    peak: Option<Peak>,
    is_holding: bool,
}

#[derive(Debug)]
struct Peak {
    logged_at: Instant,
    logged_percent: u64,
    has_notified: bool,
}

impl Watch {
    pub(super) fn is_holding(&self) -> bool {
        self.is_holding
    }

    pub(super) fn observe(&mut self, reading: Reading, now: Instant) -> Step {
        let mut step = Step::default();
        if !self.is_holding && reading.reaches(HOLD_PERCENT) {
            self.is_holding = true;
            step.hold = Some(true);
        } else if self.is_holding && !reading.reaches(RELEASE_PERCENT) {
            self.is_holding = false;
            step.hold = Some(false);
        }
        let percent = reading.percent();
        match &mut self.peak {
            None if reading.reaches(WARN_PERCENT) => {
                self.peak = Some(Peak {
                    logged_at: now,
                    logged_percent: percent,
                    has_notified: false,
                });
                step.log = true;
            }
            None => {}
            Some(_) if !reading.reaches(CALM_PERCENT) => {
                self.peak = None;
                step.calmed = true;
            }
            Some(peak) => {
                let is_due = reading.reaches(WARN_PERCENT)
                    && (percent >= peak.logged_percent + LOG_STEP_PERCENT
                        || now.saturating_duration_since(peak.logged_at) >= LOG_EVERY);
                if is_due || step.hold == Some(true) {
                    peak.logged_at = now;
                    peak.logged_percent = percent;
                    step.log = true;
                }
            }
        }
        if step.hold == Some(true)
            && let Some(peak) = &mut self.peak
            && !peak.has_notified
        {
            peak.has_notified = true;
            step.notify = true;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 122_880;

    /// `percent` of the limit, to the file.
    fn at(percent: u64) -> Reading {
        Reading {
            open: LIMIT * percent / 100,
            limit: LIMIT,
        }
    }

    struct Clock {
        watch: Watch,
        now: Instant,
    }

    impl Clock {
        fn new() -> Self {
            Self {
                watch: Watch::default(),
                now: Instant::now(),
            }
        }

        /// One reading a minute later.
        fn minute(&mut self, reading: Reading) -> Step {
            self.now += Duration::from_secs(60);
            self.watch.observe(reading, self.now)
        }
    }

    fn quiet() -> Step {
        Step::default()
    }

    fn logged() -> Step {
        Step {
            log: true,
            ..Step::default()
        }
    }

    #[test]
    fn below_seventy_percent_nothing_happens() {
        let mut clock = Clock::new();
        for percent in [10, 50, 64, 69, 40] {
            assert_eq!(clock.minute(at(percent)), quiet(), "{percent} %");
        }
        let just_under = Reading {
            open: LIMIT * 7 / 10 - 1,
            limit: LIMIT,
        };
        assert_eq!(clock.minute(just_under), quiet());
        assert!(!clock.watch.is_holding());
    }

    #[test]
    fn a_peak_is_logged_once_then_every_ten_minutes_or_five_points_higher() {
        let mut clock = Clock::new();
        assert_eq!(clock.minute(at(70)), logged(), "the peak starts");
        for _ in 0..9 {
            assert_eq!(clock.minute(at(72)), quiet(), "not every minute");
        }
        assert_eq!(clock.minute(at(72)), logged(), "ten minutes on");
        assert_eq!(clock.minute(at(76)), quiet(), "four points up");
        assert_eq!(clock.minute(at(77)), logged(), "five points up");
        assert_eq!(
            clock.minute(at(67)),
            quiet(),
            "between 65 and 70 the peak goes on"
        );
        for _ in 0..12 {
            assert_eq!(clock.minute(at(68)), quiet(), "and says nothing");
        }
        assert_eq!(
            clock.minute(at(71)),
            logged(),
            "back over 70 after ten minutes"
        );
        assert_eq!(
            clock.minute(at(64)),
            Step {
                calmed: true,
                ..Step::default()
            }
        );
        assert_eq!(clock.minute(at(70)), logged(), "a new peak");
    }

    #[test]
    fn agents_are_held_from_eighty_five_until_under_eighty() {
        let mut clock = Clock::new();
        assert_eq!(clock.minute(at(84)), logged());
        assert_eq!(
            clock.minute(at(85)),
            Step {
                log: true,
                notify: true,
                hold: Some(true),
                calmed: false,
            }
        );
        assert!(clock.watch.is_holding());
        for percent in [90, 84, 81, 80] {
            assert!(clock.minute(at(percent)).hold.is_none(), "{percent} %");
            assert!(clock.watch.is_holding(), "still held at {percent} %");
        }
        let released = clock.minute(at(79));
        assert_eq!(released.hold, Some(false));
        assert!(!released.notify);
        assert!(!clock.watch.is_holding());
        assert!(
            clock.minute(at(84)).hold.is_none(),
            "84 % does not hold again"
        );
    }

    #[test]
    fn the_person_hears_once_per_peak() {
        let mut clock = Clock::new();
        assert!(clock.minute(at(90)).notify, "straight into a hold");
        assert_eq!(clock.minute(at(79)).hold, Some(false));
        let again = clock.minute(at(86));
        assert_eq!(again.hold, Some(true), "held again");
        assert!(again.log, "and logged");
        assert!(!again.notify, "but the same peak is not told twice");
        assert_eq!(clock.minute(at(60)).hold, Some(false));
        assert!(clock.minute(at(88)).notify, "a new peak is told");
    }

    #[test]
    fn a_reading_straight_from_calm_to_full_does_everything_at_once() {
        let mut clock = Clock::new();
        assert_eq!(clock.minute(at(20)), quiet());
        assert_eq!(
            clock.minute(at(99)),
            Step {
                log: true,
                notify: true,
                hold: Some(true),
                calmed: false,
            }
        );
        assert_eq!(
            clock.minute(at(10)),
            Step {
                log: false,
                notify: false,
                hold: Some(false),
                calmed: true,
            }
        );
    }
}
