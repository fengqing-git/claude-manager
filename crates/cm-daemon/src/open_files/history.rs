//! What a bug report carries (`system-files.json`): the readings of the last few hours, the
//! fullest one since the daemon started with the programs that held the most then, and a
//! reading taken as the report is gathered. Program names and process ids only, never paths.

use std::collections::VecDeque;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::level::{HOLD_PERCENT, RELEASE_PERCENT, WARN_PERCENT};
use super::source::{Holder, Reading};

/// Three hours of readings, one a minute.
const KEPT: usize = 180;

#[derive(Debug, Default)]
pub(super) struct History {
    recent: VecDeque<(Timestamp, Reading)>,
    peak: Option<Peak>,
}

#[derive(Debug, Clone)]
struct Peak {
    at: Timestamp,
    reading: Reading,
    /// Read only when the peak reached the warning share.
    holders: Vec<Holder>,
}

impl History {
    /// Whether `reading` is fuller than any so far.
    pub(super) fn is_new_peak(&self, reading: Reading) -> bool {
        self.peak
            .as_ref()
            .is_none_or(|peak| reading.is_fuller_than(peak.reading))
    }

    /// Keeps a reading; `holders` when they were read with it.
    pub(super) fn record(&mut self, at: Timestamp, reading: Reading, holders: Option<&[Holder]>) {
        if self.recent.len() == KEPT {
            self.recent.pop_front();
        }
        self.recent.push_back((at, reading));
        if self.is_new_peak(reading) {
            self.peak = Some(Peak {
                at,
                reading,
                holders: holders.map(<[Holder]>::to_vec).unwrap_or_default(),
            });
        }
    }

    /// `system-files.json`, with `now` read just before when it could be.
    pub(super) fn report(
        &self,
        now: Option<(Timestamp, Reading, Vec<Holder>)>,
        is_holding: bool,
    ) -> Value {
        let mut report = json!({
            "warnPercent": WARN_PERCENT,
            "holdPercent": HOLD_PERCENT,
            "resumeBelowPercent": RELEASE_PERCENT,
            "agentsHeld": is_holding,
        });
        if let Some((at, reading, holders)) = now {
            report["now"] = described(at, reading, &holders);
        }
        if let Some(peak) = &self.peak {
            report["peak"] = described(peak.at, peak.reading, &peak.holders);
        }
        report["recent"] = self
            .recent
            .iter()
            .map(|(at, reading)| json!({"at": at, "open": reading.open, "limit": reading.limit}))
            .collect();
        report
    }

    pub(super) fn is_empty(&self) -> bool {
        self.recent.is_empty()
    }
}

fn described(at: Timestamp, reading: Reading, holders: &[Holder]) -> Value {
    let mut described = json!({
        "at": at,
        "open": reading.open,
        "limit": reading.limit,
        "percent": reading.percent(),
    });
    if !holders.is_empty() {
        described["programs"] = json!(holders);
    }
    described
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(open: u64) -> Reading {
        Reading { open, limit: 1000 }
    }

    fn minute(index: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + index * 60).unwrap()
    }

    fn codex() -> Vec<Holder> {
        vec![
            Holder {
                name: "codex".into(),
                pid: 812,
                open: 400,
            },
            Holder {
                name: "node".into(),
                pid: 90,
                open: 120,
            },
        ]
    }

    #[test]
    fn keeps_three_hours_and_the_fullest_reading_with_who_held_the_files() {
        let mut history = History::default();
        assert!(history.is_empty());
        for index in 0..200 {
            let open = if index == 50 { 900 } else { 300 };
            let holders = (index == 50).then(codex);
            history.record(minute(index), reading(open), holders.as_deref());
        }
        let report = history.report(None, false);
        let recent = report["recent"].as_array().unwrap();
        assert_eq!(recent.len(), KEPT);
        assert_eq!(
            recent[0]["at"],
            json!(minute(20)),
            "the oldest readings went"
        );
        assert_eq!(recent[KEPT - 1]["open"], 300);
        assert_eq!(
            report["peak"],
            json!({
                "at": minute(50), "open": 900, "limit": 1000, "percent": 90,
                "programs": [
                    {"name": "codex", "pid": 812, "open": 400},
                    {"name": "node", "pid": 90, "open": 120},
                ],
            }),
            "the peak outlives the readings around it"
        );
        assert!(report.get("now").is_none());
        assert_eq!(
            (
                &report["warnPercent"],
                &report["holdPercent"],
                &report["resumeBelowPercent"],
                &report["agentsHeld"]
            ),
            (&json!(70), &json!(85), &json!(80), &json!(false))
        );
    }

    #[test]
    fn a_reading_as_full_as_the_peak_does_not_replace_it() {
        let mut history = History::default();
        history.record(minute(0), reading(800), Some(&codex()));
        assert!(!history.is_new_peak(reading(800)));
        history.record(minute(1), reading(800), None);
        let report = history.report(Some((minute(2), reading(100), codex()[1..].to_vec())), true);
        assert_eq!(report["peak"]["at"], json!(minute(0)));
        assert_eq!(report["peak"]["programs"][0]["name"], "codex");
        assert_eq!(
            report["now"],
            json!({
                "at": minute(2), "open": 100, "limit": 1000, "percent": 10,
                "programs": [{"name": "node", "pid": 90, "open": 120}],
            })
        );
        assert_eq!(report["agentsHeld"], true);
    }

    #[test]
    fn a_quiet_peak_names_no_programs() {
        let mut history = History::default();
        history.record(minute(0), reading(200), None);
        let report = history.report(None, false);
        assert!(report["peak"].get("programs").is_none(), "{report}");
        let text = report.to_string();
        assert!(!text.contains('/'), "no paths: {text}");
    }
}
