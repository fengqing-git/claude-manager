//! What runs in the background for 協作 (the computer's 「機器與作業」): the jobs of 駕駛員 and the
//! members, the build slots every account shares, and how the project's other build machines
//! stand. A job's command and output are shown as a tool's whole output is, each line that looks
//! like it holds a secret masked by the computer.

use cm_chat_proto::{InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::task::CrewText;
use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    CrewJobState {
        Running,
        Exited,
        /// Its program went away before it said how the job ended.
        Lost,
    }
}

/// One background job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewJob {
    /// The computer's id for it.
    pub id: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// Absent: the goal's 駕駛員.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default)]
    pub command: CrewCommandText,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_detached: bool,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewJobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub started_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
    /// Its last lines: at most [`CREW_JOB_TAIL_BYTES`](crate::api::limits::CREW_JOB_TAIL_BYTES).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<CrewText>,
}

/// `crew.jobs`: a project's running jobs and the latest ended, at most
/// [`MAX_CREW_JOBS`](crate::api::limits::MAX_CREW_JOBS), in pages. `crew.watch` says `job` when
/// they changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewJobsQuery {
    pub project: String,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewJobs {
    pub project: String,
    #[serde(default)]
    pub jobs: Vec<CrewJob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.stopJob`. The answer is the job as it then stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopCrewJob {
    pub project: String,
    pub job: String,
}

/// `crew.machines`. The project's status command is not run more often for a phone: the
/// computer answers from what it last read, at most 20 seconds old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewMachinesQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMachines {
    pub project: String,
    #[serde(default)]
    pub build_slots: CrewBuildSlots,
    /// As the project's status command says, read as untrusted text; at most
    /// [`MAX_CREW_MACHINES`](crate::api::limits::MAX_CREW_MACHINES).
    #[serde(default)]
    pub machines: Vec<CrewMachine>,
    /// Why the status command last failed, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Timestamp>,
    /// The project has a status command.
    #[serde(default)]
    pub has_command: bool,
}

/// The build slots every account's jobs share on the computer; agents do not queue here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBuildSlots {
    #[serde(default)]
    pub slots: u32,
    #[serde(default)]
    pub running: Vec<CrewSlotUse>,
    /// In the order they will get a slot.
    #[serde(default)]
    pub queued: Vec<CrewSlotUse>,
}

/// One holder of, or waiter for, a build slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewSlotUse {
    /// The account's name.
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<InstanceId>,
    /// The task it builds for, when it is one of 協作's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// What it runs, shortened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub since: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMachine {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
    #[serde(default)]
    pub running: Vec<CrewMachineEntry>,
    #[serde(default)]
    pub queued: Vec<CrewMachineEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMachineEntry {
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
}
