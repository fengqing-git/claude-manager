//! When a window runs out at the rate it is used now (`docs/crew.md`〈額度快用完〉): the
//! shares each window was read at lately, kept in memory, and the rise from the first to the
//! last of them. Nothing is said from too few readings, from stale ones, or when the window
//! resets first.

use std::collections::{HashMap, VecDeque};

use cm_proto::{TeamQuotaReading, TeamQuotaWindow};
use jiff::{SignedDuration, Timestamp};

/// The last reading must be this recent to go on from.
const FRESH_FOR: SignedDuration = SignedDuration::from_hours(1);
/// Readings it takes, at the least.
const LEAST_READINGS: usize = 3;
/// Readings kept of a window.
const MOST_READINGS: usize = 120;
/// Resets this close are one: sources round them differently.
const SAME_RESET: SignedDuration = SignedDuration::from_mins(5);

/// How far back the rate is taken, and the least time its readings must span.
fn span_of(window: TeamQuotaWindow) -> (SignedDuration, SignedDuration) {
    match window {
        TeamQuotaWindow::FiveHour => (SignedDuration::from_hours(1), SignedDuration::from_mins(10)),
        TeamQuotaWindow::Weekly => (
            SignedDuration::from_hours(12),
            SignedDuration::from_hours(1),
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    worker: String,
    window: TeamQuotaWindow,
    minutes: Option<u32>,
    name: Option<String>,
}

impl Key {
    fn of(worker: &str, reading: &TeamQuotaReading) -> Self {
        Self {
            worker: worker.to_owned(),
            window: reading.window,
            minutes: reading.minutes,
            name: reading.name.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Point {
    at: Timestamp,
    used: f64,
    resets_at: Option<Timestamp>,
}

/// The recent readings of every window read.
#[derive(Debug, Default)]
pub(crate) struct Trends {
    points: HashMap<Key, VecDeque<Point>>,
}

impl Trends {
    /// Keeps `worker`'s windows as they read now; a window that reset starts over.
    pub(crate) fn note(&mut self, worker: &str, windows: &[TeamQuotaReading]) {
        for reading in windows {
            let Some(used) = reading.used_percent else {
                continue;
            };
            if reading.is_stale {
                continue;
            }
            let used = f64::from(used);
            let points = self.points.entry(Key::of(worker, reading)).or_default();
            if let Some(last) = points.back() {
                if last.at >= reading.observed_at {
                    continue;
                }
                // It reset, or a source says less was used: the rise starts over.
                if !is_same_reset(last.resets_at, reading.resets_at) || used < last.used {
                    points.clear();
                }
            }
            points.push_back(Point {
                at: reading.observed_at,
                used,
                resets_at: reading.resets_at,
            });
            let (back, _) = span_of(reading.window);
            while points.len() > MOST_READINGS
                || points
                    .front()
                    .is_some_and(|first| first.at + back < reading.observed_at)
            {
                points.pop_front();
            }
        }
    }

    /// When `reading` of `worker` runs out at the rate its recent readings rose, if that is
    /// before it resets.
    pub(crate) fn runs_out(
        &self,
        worker: &str,
        reading: &TeamQuotaReading,
        now: Timestamp,
    ) -> Option<Timestamp> {
        if reading.is_stale || reading.is_limited {
            return None;
        }
        let points = self.points.get(&Key::of(worker, reading))?;
        let last = points.back()?;
        let resets_at = last.resets_at?;
        if last.at + FRESH_FOR < now || !is_same_reset(last.resets_at, reading.resets_at) {
            return None;
        }
        let (back, least) = span_of(reading.window);
        let recent: Vec<&Point> = points
            .iter()
            .filter(|point| point.at + back >= last.at)
            .collect();
        let first = recent.first()?;
        let span = last.at.duration_since(first.at);
        let rise = last.used - first.used;
        if recent.len() < LEAST_READINGS || span < least || rise <= 0.0 || last.used >= 100.0 {
            return None;
        }
        let left = (100.0 - last.used) / rise * span.as_secs_f64();
        let at = last
            .at
            .checked_add(SignedDuration::try_from_secs_f64(left).ok()?)
            .ok()?;
        (at < resets_at).then_some(at)
    }
}

fn is_same_reset(one: Option<Timestamp>, other: Option<Timestamp>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one.duration_since(other).abs() <= SAME_RESET,
        (one, other) => one.is_none() && other.is_none(),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::TeamQuotaSource;

    use super::*;

    fn at(minutes: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap() + SignedDuration::from_mins(minutes)
    }

    fn reading(minutes: i64, used: u8, resets_in: i64) -> TeamQuotaReading {
        TeamQuotaReading {
            window: TeamQuotaWindow::FiveHour,
            minutes: Some(300),
            name: None,
            source: Some(TeamQuotaSource::ClaudeCode),
            used_percent: Some(used),
            resets_at: Some(at(resets_in)),
            is_limited: false,
            is_stale: false,
            observed_at: at(minutes),
            runs_out_at: None,
        }
    }

    #[test]
    fn the_rise_of_the_last_hour_says_when_it_runs_out_before_the_reset() {
        let mut trends = Trends::default();
        for (minutes, used) in [(0, 40), (10, 45), (20, 50)] {
            trends.note("w", &[reading(minutes, used, 300)]);
        }
        // 10 points in 20 minutes: the 50 left go in 100 minutes.
        let last = reading(20, 50, 300);
        assert_eq!(trends.runs_out("w", &last, at(25)), Some(at(120)));
        assert_eq!(trends.runs_out("other", &last, at(25)), None);
        // The window resets first.
        let mut late = Trends::default();
        for (minutes, used) in [(0, 40), (10, 45), (20, 50)] {
            late.note("w", &[reading(minutes, used, 60)]);
        }
        assert_eq!(late.runs_out("w", &reading(20, 50, 60), at(25)), None);
    }

    #[test]
    fn nothing_is_said_from_too_few_flat_or_stale_readings() {
        let mut trends = Trends::default();
        trends.note("w", &[reading(0, 40, 300)]);
        trends.note("w", &[reading(10, 45, 300)]);
        assert_eq!(
            trends.runs_out("w", &reading(10, 45, 300), at(11)),
            None,
            "two"
        );
        trends.note("w", &[reading(20, 50, 300)]);
        assert_eq!(
            trends.runs_out("w", &reading(20, 50, 300), at(20 + 61)),
            None,
            "the last is over an hour old"
        );
        let stale = TeamQuotaReading {
            is_stale: true,
            ..reading(20, 50, 300)
        };
        assert_eq!(trends.runs_out("w", &stale, at(21)), None);
        let mut flat = Trends::default();
        for minutes in [0, 10, 20] {
            flat.note("w", &[reading(minutes, 50, 300)]);
        }
        assert_eq!(flat.runs_out("w", &reading(20, 50, 300), at(21)), None);
        let mut quick = Trends::default();
        for minutes in [0, 2, 4] {
            quick.note(
                "w",
                &[reading(minutes, 50 + u8::try_from(minutes).unwrap(), 300)],
            );
        }
        assert_eq!(
            quick.runs_out("w", &reading(4, 54, 300), at(5)),
            None,
            "four minutes say too little"
        );
    }

    #[test]
    fn a_window_that_reset_starts_over() {
        let mut trends = Trends::default();
        for (minutes, used) in [(0, 80), (10, 85), (20, 90)] {
            trends.note("w", &[reading(minutes, used, 30)]);
        }
        trends.note("w", &[reading(40, 2, 330)]);
        assert_eq!(trends.runs_out("w", &reading(40, 2, 330), at(41)), None);
        // Less used without a new reset, as another source reads it.
        let mut lower = Trends::default();
        for (minutes, used) in [(0, 40), (10, 45), (20, 50), (25, 48)] {
            lower.note("w", &[reading(minutes, used, 300)]);
        }
        assert_eq!(lower.runs_out("w", &reading(25, 48, 300), at(26)), None);
    }

    #[test]
    fn resets_a_source_rounds_differently_are_one() {
        let mut trends = Trends::default();
        for (minutes, used, seconds) in [(0, 40, 0), (10, 45, 30), (20, 50, -20)] {
            let mut reading = reading(minutes, used, 300);
            reading.resets_at = Some(at(300) + SignedDuration::from_secs(seconds));
            trends.note("w", &[reading]);
        }
        assert_eq!(
            trends.runs_out("w", &reading(20, 50, 300), at(25)),
            Some(at(120))
        );
    }
}
