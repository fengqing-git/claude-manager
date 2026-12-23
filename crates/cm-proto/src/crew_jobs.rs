//! Background host jobs of leads and members, the shared build slots, and the status of other
//! build machines (`docs/crew.md`).

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::CrewDisk;

/// Most of a job's command that is shown, in characters.
pub const MAX_CREW_JOB_COMMAND_CHARS: usize = 1000;
/// As much of a job's last output as is shown, in bytes.
pub const MAX_CREW_JOB_TAIL_BYTES: usize = 4 * 1024;
/// Most jobs one `crew.jobs` answer holds: the running ones and the latest ended.
pub const MAX_CREW_JOBS: usize = 200;
/// Most machines a project's status command may name, and most entries in each of its lists.
pub const MAX_CREW_MACHINES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewJobState {
    Running,
    Exited,
    /// Its host program went away before it said how the job ended.
    Lost,
}

/// One background job (the `crew.job` event). Its command and output may hold secrets: they are
/// never logged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewJob {
    /// The daemon's id for it, unique on this computer.
    pub id: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// Absent: the goal's lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    pub command: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_detached: bool,
    pub state: CrewJobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exit_code: Option<i32>,
    /// It was stopped, by someone or as its session ended: its exit code is no failure of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_stopped: bool,
    pub started_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
    /// Its last lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tail: Option<String>,
    /// The process that runs it on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub pid: Option<u32>,
    /// Where its output goes, when it has a file of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub log: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewJobTarget {
    pub project: String,
    pub job: String,
}

/// One holder of, or waiter for, a build slot of this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewSlotUse {
    /// The account's name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub account: Option<InstanceId>,
    /// The crew task it builds for, when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    /// What it runs, shortened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub label: Option<String>,
    pub since: Timestamp,
}

/// The build slots every account's host jobs share. Agents on this computer do not queue here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBuildSlots {
    pub slots: u32,
    pub running: Vec<CrewSlotUse>,
    /// In the order they will get a slot.
    pub queued: Vec<CrewSlotUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMachineEntry {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub since: Option<Timestamp>,
}

/// One machine as the project's status command reports it (untrusted, bounded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMachine {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub slots: Option<u32>,
    pub running: Vec<CrewMachineEntry>,
    pub queued: Vec<CrewMachineEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewDisk>>"))]
    pub disks: Vec<CrewDisk>,
}

/// `crew.machines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMachines {
    pub project: String,
    pub build_slots: CrewBuildSlots,
    pub machines: Vec<CrewMachine>,
    /// Why the project's status command last failed, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checked_at: Option<Timestamp>,
    /// The project has a status command.
    pub has_command: bool,
    /// Members' conversations on this computer, which have a limit of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chats: Option<CrewChatSeats>,
    /// This computer's volumes: those of the project's folders first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<CrewDisk>>"))]
    pub disks: Vec<CrewDisk>,
}

/// How many members' conversations are open, of how many there may be, and how many tasks wait
/// for one; across every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewChatSeats {
    pub in_use: u32,
    pub limit: u32,
    pub waiting: u32,
}
