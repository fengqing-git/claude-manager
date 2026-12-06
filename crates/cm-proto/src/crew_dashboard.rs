//! The project's dashboard (`docs/crew.md`): the numbers its dashboard command prints, read on
//! this computer every 10 minutes while the project has open goals, with one value a day kept
//! for a trend.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// Most metrics one reading keeps.
pub const MAX_CREW_METRICS: usize = 12;
/// Days a metric's trend goes back, today included.
pub const CREW_METRIC_DAYS: usize = 30;
/// Longest metric key, in characters: letters, digits, `_`, `-`, `.` and `:`.
pub const MAX_CREW_METRIC_KEY_CHARS: usize = 40;
/// Longest label, in characters; a longer one is cut.
pub const MAX_CREW_METRIC_LABEL_CHARS: usize = 40;
/// Longest unit, in characters; a longer one is cut.
pub const MAX_CREW_METRIC_UNIT_CHARS: usize = 12;
/// Most problems one run tells of.
pub const MAX_CREW_DASHBOARD_PROBLEMS: usize = 8;

/// What the dashboard says of the work as a whole, such as whether the working branch builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDashboardStatus {
    Green,
    Red,
}

/// The way a metric gets better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewMetricBetter {
    Up,
    Down,
}

/// A metric's value on one day: the last one read that day, on this computer's clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMetricDay {
    pub day: Date,
    pub value: f64,
}

/// One number of the latest reading, as the command printed it (untrusted, bounded).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMetric {
    pub key: String,
    /// The key when the command gave none.
    pub label: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub better: Option<CrewMetricBetter>,
    /// Its value on each of the last [`CREW_METRIC_DAYS`] days that have one, oldest first.
    pub days: Vec<CrewMetricDay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDashboardProblemKind {
    /// The command could not be started; `detail` says why.
    NotRun,
    /// It did not end within 60 seconds.
    TimedOut,
    /// It ended with `code` other than 0, or by a signal (no `code`); `detail` is the last line
    /// it printed on stderr.
    Exited,
    /// What it printed is not a JSON object with a `metrics` list, or is longer than 16 KiB.
    NotJson,
    /// The metric at `metric` is left out, for `fault`.
    Metric,
    /// It printed `count` metrics: the first [`MAX_CREW_METRICS`] are kept.
    TooMany,
    /// Its `status` is neither `green` nor `red`, so none is shown.
    Status,
}

/// What is wrong with a metric the command printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewMetricFault {
    /// It is not a JSON object.
    NotObject,
    /// `key` is missing, too long, or holds more than letters, digits, `_`, `-`, `.` and `:`.
    Key,
    /// A metric before it has the same key.
    Repeated,
    /// `value` is missing or not a number.
    Value,
    /// `better` is neither `up` nor `down`.
    Better,
}

/// One thing that went wrong the last time the command ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDashboardProblem {
    pub kind: CrewDashboardProblemKind,
    /// `exited`: its exit code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub code: Option<i32>,
    /// `metric`: its place in the list, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub metric: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub fault: Option<CrewMetricFault>,
    /// `too_many`: how many it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub count: Option<u32>,
    /// Words of the computer's or the command's (untrusted, bounded; a line that looks like it
    /// holds a secret is left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
}

/// `crew.dashboard`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDashboard {
    pub project: String,
    /// The project has a dashboard command.
    pub has_command: bool,
    /// The latest reading that worked, in the command's order.
    pub metrics: Vec<CrewMetric>,
    /// What that reading said of the work, such as the working branch's colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub status: Option<CrewDashboardStatus>,
    /// When that reading was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
    /// When the command last ended, whether it worked or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checked_at: Option<Timestamp>,
    /// What went wrong that time, at most [`MAX_CREW_DASHBOARD_PROBLEMS`]; empty when nothing did.
    pub problems: Vec<CrewDashboardProblem>,
    /// The command runs now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_checking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDashboardQuery {
    pub project: String,
    /// Runs the command now, unless it ended less than 20 seconds ago; the answer does not wait
    /// for it (`isChecking`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub refresh: bool,
}
