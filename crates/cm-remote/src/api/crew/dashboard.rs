//! A project's dashboard (`crew.dashboard`): the numbers its dashboard command prints, read on
//! the computer every 10 minutes while the project has open goals, with one value a day kept for
//! a trend. The command itself runs on the computer and is set only there; a phone sees it,
//! verbatim, in the project's workflow, and may have it run again sooner.

use serde::{Deserialize, Serialize};
use serde_json::Number;

use super::words3::{
    CrewDashboardProblemKind, CrewDashboardStatus, CrewMetricBetter, CrewMetricFault,
};
use crate::api::lenient::or_unknown;
use cm_chat_proto::Timestamp;

/// `crew.dashboard`. Needs to view; with `refresh`, to send as well.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDashboardQuery {
    pub project: String,
    /// Run the command now, unless it ended less than 20 seconds ago. The answer does not wait
    /// for it (`isChecking`); `crew.watch` says nothing of it either: read it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDashboard {
    pub project: String,
    /// The project has a dashboard command.
    #[serde(default)]
    pub has_command: bool,
    /// The latest reading that worked, in the command's order, at most
    /// [`MAX_CREW_METRICS`](crate::api::limits::MAX_CREW_METRICS).
    #[serde(default)]
    pub metrics: Vec<CrewMetric>,
    /// What that reading said of the work, such as the working branch's colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<CrewDashboardStatus>,
    /// When that reading was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<Timestamp>,
    /// When the command last ended, whether it worked or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Timestamp>,
    /// What went wrong that time; empty when nothing did.
    #[serde(default)]
    pub problems: Vec<CrewDashboardProblem>,
    /// The command runs now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_checking: bool,
}

/// One number of the latest reading, as the command printed it: its key, label and unit are
/// untrusted words, each on one line and cut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMetric {
    pub key: String,
    /// The key when the command gave none.
    #[serde(default)]
    pub label: String,
    pub value: Number,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub better: Option<CrewMetricBetter>,
    /// Its value on each of the last 30 days that have one, oldest first.
    #[serde(default)]
    pub days: Vec<CrewMetricDay>,
}

/// A metric's value on one day: the last one read that day, on the computer's clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMetricDay {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub value: Number,
}

/// One thing that went wrong the last time the command ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDashboardProblem {
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewDashboardProblemKind,
    /// `exited`: its exit code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    /// `metric`: its place in the list, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<CrewMetricFault>,
    /// `tooMany`: how many it printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// Words of the computer's or the command's: untrusted, cut, without paths, and with lines
    /// that look like they hold a secret replaced with `…`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
