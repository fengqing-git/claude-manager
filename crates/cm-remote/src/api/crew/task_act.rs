//! What a phone has a task do: a message, an answer, a stop, another member, a merge or a close.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::task::CrewTask;
use super::words::{CrewClosedHow, CrewDelivery, CrewDeliveryState, CrewMergeResult};
use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// `crew.send`: a message to a task, in any state. The same `key` again answers as the first
/// time. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendCrewTask {
    pub key: String,
    pub task: String,
    pub text: String,
    /// Ids from `crew.finishImage`, added for the task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Stops the turn under way so that it goes in at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interrupt: bool,
}

impl fmt::Debug for SendCrewTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SendCrewTask")
            .field("task", &self.task)
            .field("text", &Length(self.text.len()))
            .field("images", &self.images.len())
            .field("interrupt", &self.interrupt)
            .finish_non_exhaustive()
    }
}

/// The receipt: what exactly happened to the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewSent {
    pub id: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub when: CrewDelivery,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewDeliveryState,
    pub task: Box<CrewTask>,
}

/// `crew.answer`: an answer to the question of that id. `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewTask {
    pub task: String,
    pub question: String,
    pub answer: String,
}

impl fmt::Debug for AnswerCrewTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AnswerCrewTask")
            .field("task", &self.task)
            .field("question", &self.question)
            .field("answer", &Length(self.answer.len()))
            .finish()
    }
}

/// `crew.stopTask`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopCrewTask {
    pub task: String,
}

/// `crew.moveTask`: another member card goes on with it, from its branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewTask {
    pub task: String,
    pub member: String,
}

/// `crew.mergeTasks`: 1 to [`MAX_CREW_MERGES`](crate::api::limits::MAX_CREW_MERGES) tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergeCrewTasks {
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMerges {
    /// In the order asked.
    #[serde(default)]
    pub merges: Vec<CrewMerge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMerge {
    pub task: CrewTask,
    #[serde(default, deserialize_with = "or_unknown")]
    pub result: CrewMergeResult,
    /// With `conflict`: the files in conflict, relative to the repository; the goal's branch is
    /// as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// In plain words, without paths or addresses: with `refused`, why; with `merged` and
    /// `nothing`, what keeps its worktree where it is, or why the task goes on all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// With `merged`: the project hands its work in (交件), and the task went to its queue
    /// rather than into the goal's branch; it closes once the queue merged it. `reason` says
    /// so, for a phone that does not know this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_handed_in: bool,
}

/// `crew.closeTask`: `accepted`, `kept` or `discarded`. The phone asks before `discarded`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseCrewTask {
    pub task: String,
    #[serde(deserialize_with = "super::words::known")]
    pub how: CrewClosedHow,
}
