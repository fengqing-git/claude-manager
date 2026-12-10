//! Handing finished work to the project's own merge queue, and what of the project's settings
//! runs on the computer: a phone is shown those settings, verbatim, and changes none of them.

use std::fmt;

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::words::words;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

words! {
    CrewHandInState {
        /// The hand-in command runs.
        Sending,
        Queued,
        Verifying,
        Merged,
        Rejected,
        Withdrawn,
    }

    /// What the person does about a task's hand-in (`crew.handIn`). The phone asks before
    /// `withdraw` and `release`.
    CrewHandInStep {
        Withdraw,
        /// Tasks that depend on it no longer wait for it (「不用等」).
        Release,
        /// Without a status command: the person says it merged, or was rejected.
        MarkMerged,
        MarkRejected,
    }
}

/// A task's latest hand-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandIn {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewHandInState,
    /// The project's own id of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// With `queued`: its place, when the status command says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// With `rejected`: why, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The commit handed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// With `merged`: the commit the project says it became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_commit: Option<String>,
    /// No status command: the person or 駕駛員 marks it merged or rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
    /// Tasks that depend on it no longer wait for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_released: bool,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Timestamp>,
}

/// `crew.handIn`. The answer is the task. `Debug` leaves the reason out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HandInCrewTask {
    pub task: String,
    #[serde(deserialize_with = "super::words::known")]
    pub step: CrewHandInStep,
    /// With `mark_rejected`: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// With `mark_merged`: the commit it became, when it is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

impl fmt::Debug for HandInCrewTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HandInCrewTask")
            .field("task", &self.task)
            .field("step", &self.step)
            .field(
                "reason",
                &self.reason.as_ref().map(|reason| Length(reason.len())),
            )
            .field("commit", &self.commit)
            .finish()
    }
}

/// What of a project runs on the computer, and how its worktrees are kept. The commands are
/// shown verbatim and set only at the computer; `crew.updateProject` takes no command field.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWorkflow {
    /// Hands a finished task in: with it, merging a task hands it in (「合併就是交件」).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_in: Option<CrewCommandText>,
    /// Prints how a hand-in stands; without it, the person or 駕駛員 marks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_in_status: Option<CrewCommandText>,
    /// Commands members may run themselves; at most
    /// [`MAX_CREW_MEMBER_COMMANDS`](crate::api::limits::MAX_CREW_MEMBER_COMMANDS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_commands: Vec<CrewCommandText>,
    /// Says how other build machines stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_command: Option<CrewCommandText>,
    /// Worktrees stay after a confirmed merge; otherwise they are cleaned up (「合併後清掉」).
    #[serde(default)]
    pub keep_merged_worktrees: bool,
    /// Worktrees made ahead for tasks to come, 0–3.
    #[serde(default)]
    pub spare_worktrees: u32,
    /// `crew3`: prints the project's numbers for its dashboard (`crew.dashboard`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dashboard: Option<CrewCommandText>,
}

impl CrewWorkflow {
    /// Whether merging a task of the project hands it in.
    pub fn has_hand_in(&self) -> bool {
        self.hand_in.is_some()
    }
}
