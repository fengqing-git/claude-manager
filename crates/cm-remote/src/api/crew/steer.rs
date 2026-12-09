//! Steering several tasks at once and trying another way: versions of one spec, a fork with a
//! new direction, one action on many tasks, and a goal's 駕駛員 going on in a new conversation.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::refusal::CrewRefusal;
use super::words::{CrewClosedHow, words};
use crate::redact::Length;

words! {
    /// What `crew.batch` does to each task.
    CrewBatchAction {
        /// With `text`: a message to each.
        Send,
        /// With `how`: `accepted` or `kept`.
        Close,
        /// With `member`: another card goes on with each.
        Move,
        /// Needs the switch to send only, as `crew.stopTask`.
        Stop,
        /// Ahead of everything that waits.
        First,
        /// A stopped task goes on, as after an update stopped them all (「全部繼續」).
        Continue,
    }
}

/// One of several tasks given the same spec, to pick one to merge.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewVariant {
    /// Shared by the tasks of one spec.
    #[serde(default)]
    pub group: String,
    /// From 1.
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub of: u32,
}

/// `crew.forkTask`: a new task with the same spec and a direction, from the original's branch as
/// it is now; the original goes on. The same `key` again answers as the first time. The answer
/// is the new task. `Debug` leaves the direction out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ForkCrewTask {
    pub key: String,
    pub task: String,
    /// What the new one tries instead.
    pub direction: String,
    /// A member card's id; absent: the original's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

impl fmt::Debug for ForkCrewTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ForkCrewTask")
            .field("task", &self.task)
            .field("direction", &Length(self.direction.len()))
            .field("member", &self.member)
            .finish_non_exhaustive()
    }
}

/// `crew.batch`: one action on 1–[`MAX_CREW_BATCH`](crate::api::limits::MAX_CREW_BATCH) tasks,
/// each checked and answering for itself. The same `key` again answers as the first time.
/// `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBatch {
    pub key: String,
    pub tasks: Vec<String>,
    #[serde(deserialize_with = "super::words::known")]
    pub action: CrewBatchAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::words::known_if_given"
    )]
    pub how: Option<CrewClosedHow>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
}

impl fmt::Debug for CrewBatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewBatch")
            .field("tasks", &self.tasks.len())
            .field("action", &self.action)
            .field("text", &self.text.as_ref().map(|text| Length(text.len())))
            .field("how", &self.how)
            .field("member", &self.member)
            .finish_non_exhaustive()
    }
}

/// What became of each task, in the order asked.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBatchResult {
    #[serde(default)]
    pub outcomes: Vec<CrewBatchOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBatchOutcome {
    /// The task's id.
    pub id: String,
    /// Why it was not done; absent: it was. `crew.watch` brings the task as it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<CrewRefusal>,
}

/// `crew.openGoalAnew`: the goal's 駕駛員 goes on in a new conversation, from its brief, the open
/// items, the handbook and what the earlier one summarized last; the earlier record is kept. As
/// the computer's 「開新對話接手」 when the record grew too large (`CrewGoal::record`). The
/// answer is the goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenCrewGoalAnew {
    pub goal: String,
}
