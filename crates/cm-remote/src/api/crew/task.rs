//! Tasks: each one member's conversation, usually in a worktree of its own, which never comes
//! this way; its branch does.

use std::fmt;

use cm_chat_proto::{ChatRef, Timestamp};
use serde::{Deserialize, Serialize};

use super::goal::CrewWiderFolder;
use super::runs::CrewRunsWith;
use super::words::{
    CrewActivityKind, CrewActor, CrewClosedHow, CrewDelivery, CrewDeliveryState, CrewHistoryKind,
    CrewMergeResult, CrewNext, CrewOutcome, CrewQuestionTo, CrewShortage, CrewSpeaker,
    CrewStopReason, CrewTaskState, CrewTextOf, CrewWaitReason, CrewWorkspace,
};
use super::worker::CrewWorkerRef;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// A text that may be cut: its start, and how long all of it is, in bytes, when that is more.
/// `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewText {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

impl fmt::Debug for CrewText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewText")
            .field("text", &Length(self.text.len()))
            .field("total", &self.total)
            .finish()
    }
}

/// One task as lists show it, and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTask {
    pub id: String,
    pub goal: String,
    pub project: String,
    #[serde(default)]
    pub title: String,
    /// The project's own number for it, as 監工 gave it.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The member card it was given to; `None` once the card is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// The card's name as it was.
    #[serde(default)]
    pub member_name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    #[serde(default)]
    pub worker_name: String,
    /// What it works with now.
    #[serde(flatten)]
    pub runs: CrewRunsWith,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewTaskState,
    /// Whose move it is, and what.
    #[serde(default, deserialize_with = "or_unknown")]
    pub next: CrewNext,
    /// With `working`: what it does now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<CrewActivity>,
    /// With `waiting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<CrewWait>,
    /// With `asking`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<CrewQuestion>,
    /// With `stopped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<CrewStop>,
    /// With `done`, and kept once closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<CrewOutcome>,
    /// The first sentences of its report, or of its latest progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// With `closed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<CrewClosed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Capacities it takes while it works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub workspace: CrewWorkspace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What it changed so far, as last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<CrewChanges>,
    /// An account's conversation, for `chat.open`: the running one, else its record. Absent
    /// while there is none. Speak to the member with `crew.send` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatRef>,
    /// The conversation in `chat` runs now; otherwise it is read from its record.
    #[serde(default)]
    pub is_chat_live: bool,
    /// It has a transcript of its own (`crew.transcript`): an agent on the computer.
    #[serde(default)]
    pub has_transcript: bool,
    /// While it works, the member reads messages as they come; otherwise a message waits for
    /// its turn to end, or interrupts it.
    #[serde(default)]
    pub is_live: bool,
    /// A message can go on with it; otherwise it is only read.
    #[serde(default)]
    pub can_continue: bool,
    /// Messages to it not read yet.
    #[serde(default)]
    pub unread: u32,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Timestamp>,
    /// Since when it is in this state.
    pub since: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewActivity {
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewActivityKind,
    /// The command, the file, or its own progress note, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub since: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWait {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewWaitReason,
    /// `dependency`: the tasks it waits for that are not merged or closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<String>,
    /// `capacity`: its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<String>,
    /// `resting`: when its worker is back, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// `memory`: what is short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<CrewShortage>,
    /// `folder`: what the person would have to give its worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wider: Option<CrewWiderFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewQuestion {
    pub id: String,
    /// Cut when long: `crew.taskText` has all of it.
    #[serde(default)]
    pub text: CrewText,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub to: CrewQuestionTo,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewStop {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewStopReason,
    /// What the program or provider said, in one or two lines, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewClosed {
    #[serde(default, deserialize_with = "or_unknown")]
    pub how: CrewClosedHow,
    /// With `merged`: the merge on the goal's branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub by: CrewActor,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewChanges {
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub insertions: u32,
    #[serde(default)]
    pub deletions: u32,
}

/// `crew.tasks`: a project's or one goal's tasks (one of them is needed, and with both only
/// tasks of both), newest first; with `closed` the closed ones, else the others.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTasksQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// In the title, the summary or the reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// At most [`CREW_TASKS_PAGE`](crate::api::limits::CREW_TASKS_PAGE), the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// A page holds fewer than asked for when they would not fit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskPage {
    #[serde(default)]
    pub tasks: Vec<CrewTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default)]
    pub total: u32,
}

/// `crew.taskDetail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewTask {
    pub task: String,
}

/// One task, whole but for long texts, which `crew.taskText` pages through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskDetail {
    pub task: Box<CrewTask>,
    #[serde(default)]
    pub spec: CrewText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed it runs at, when the card or 監工 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Its latest report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<CrewText>,
    /// With `closed`, while its worktree is still there: why it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// The files it changed, as many as fit.
    #[serde(default)]
    pub files: Vec<CrewChangedFile>,
    /// How many files it changed in all, when `files` does not hold each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_total: Option<u32>,
    /// What happened to it, oldest first: the latest, as many as fit.
    #[serde(default)]
    pub history: Vec<CrewHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewChangedFile {
    /// Relative to the repository.
    #[serde(default)]
    pub path: String,
    /// `None` for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHistoryEntry {
    pub at: Timestamp,
    /// Absent: Claude Manager itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<CrewSpeaker>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub what: CrewHistoryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `crew.taskText`: a page of one of a task's long texts, from byte `offset`. The answer is
/// [`ItemTextPage`](cm_chat_proto::ItemTextPage); a text it does not have is
/// `notFound{what: text}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTaskTextQuery {
    pub task: String,
    #[serde(deserialize_with = "super::words::known")]
    pub of: CrewTextOf,
    #[serde(default)]
    pub offset: u32,
}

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
