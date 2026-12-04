//! Tasks of a goal (`docs/crew.md`): each is one member's conversation, usually in a worktree
//! of its own. A task waits, works, asks, stops, is done, or is closed; a question and a stop
//! are not failures, and nothing but 監工 or the person moves a task to another member.

use cm_model::{FolderId, InstanceId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::chat::ChatRef;
use crate::crew::is_short;
use crate::team_live::{TeamDeliveryState, TeamInput};
use crate::teams::{TeamActor, TeamMemberRef};

/// Longest task title, in characters.
pub const MAX_CREW_TITLE_CHARS: usize = 120;
/// Longest spec, in bytes.
pub const MAX_CREW_SPEC_BYTES: usize = 32 * 1024;
/// Longest message to a task, in bytes.
pub const MAX_CREW_MESSAGE_BYTES: usize = 16 * 1024;
/// Longest report kept, in characters.
pub const MAX_CREW_REPORT_CHARS: usize = 30_000;
/// Most tasks one `start` call makes.
pub const MAX_CREW_START: usize = 20;
/// Most rows one `crew.tasks` answer holds.
pub const MAX_CREW_TASK_PAGE: u32 = 500;

/// Whether `id` is a task id: `t` and five lowercase letters or digits (a job's id before the
/// rewrite has four after the `t`, and is kept as it was).
pub fn is_crew_task_id(id: &str) -> bool {
    is_short(id, b't')
        || (id.len() == 5
            && id.starts_with('t')
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

/// One task as lists show it (the `crew.task` event).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTask {
    pub id: String,
    pub goal: String,
    pub project: String,
    pub title: String,
    /// The project's own number for it (an issue, a ticket), as 監工 gave it.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reference: Option<String>,
    /// The member card it was given to; `None` once the card is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// The card's name as it was.
    pub member_name: String,
    pub worker: TeamMemberRef,
    pub worker_name: String,
    /// The model it works with: as its program last said, else as 監工 or its card chose;
    /// `None` leaves it to its worker's own default, not said yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// Its reasoning effort, the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The speed it asks Codex for, when the card or 監工 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    pub state: CrewTaskState,
    /// Whose move it is, and what.
    pub next: CrewNext,
    /// With `working`: what it does now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub activity: Option<CrewActivity>,
    /// With `waiting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub wait: Option<CrewWait>,
    /// With `asking`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub question: Option<CrewQuestion>,
    /// With `stopped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub stop: Option<CrewStop>,
    /// With `done`, and kept once closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub outcome: Option<CrewOutcome>,
    /// The first sentences of its report, or of its latest progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// With `closed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub closed: Option<CrewClosed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub depends_on: Vec<String>,
    /// Capacities it takes while it works.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub uses: Vec<String>,
    pub workspace: CrewWorkspace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
    /// A path on this computer, while it exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    /// What it changed so far, as last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub changes: Option<CrewChanges>,
    /// An account's conversation, while its program runs: `chat.watch`, and with `host`
    /// `chatHost.attach` for its terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat: Option<ChatRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
    /// The account's Claude Code conversation, once it has one: `conversations` opens it when
    /// its program does not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    /// It has a transcript of its own (`crew.transcript`): an agent on this computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_transcript: bool,
    pub input: TeamInput,
    /// Messages to it not read yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub unread: u32,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub settled_at: Option<Timestamp>,
    /// Since when it is in this state.
    pub since: Timestamp,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewTaskState {
    Waiting,
    Working,
    /// It asked; the answer goes on in its conversation.
    Asking,
    Stopped,
    /// It reported; 監工 merges it, closes it or sends it more.
    Done,
    Closed,
}

/// Whose move it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewNext {
    /// It starts or goes on by itself.
    Itself,
    /// The member works.
    Member,
    /// 監工 answers, merges, closes, sends more, moves or stops it.
    Lead,
    /// The person answers, signs a worker in, or unblocks it.
    You,
    Nobody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewActivity {
    pub kind: CrewActivityKind,
    /// The command, the file, or its own progress note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    pub since: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewActivityKind {
    /// Its program, Linux or worktree is getting ready.
    Starting,
    /// The model writes.
    Thinking,
    /// A command runs.
    Command,
    /// Another tool runs.
    Tool,
    /// Between turns, about to go on (a transient error, a nudge).
    Retrying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWait {
    pub reason: CrewWaitReason,
    /// `dependency`: the tasks it waits for that are not merged or closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub tasks: Vec<String>,
    /// `capacity`: its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub capacity: Option<String>,
    /// `resting`: when its worker is back, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// `memory`: what is short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub short: Option<CrewShortage>,
    /// `folder`: what the person would have to give its worker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub wider: Option<CrewWiderFolder>,
}

/// A shared folder around the project's, which an account gets only from the person
/// (`crew.giveFolder`): the project's own folder cannot be shared by itself inside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWiderFolder {
    pub folder: FolderId,
    /// On this computer.
    pub path: String,
    pub account: InstanceId,
    /// The account's.
    pub name: String,
}

/// What a wait for memory is short of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewShortage {
    /// This computer's memory.
    Computer,
    /// The memory of the worker's Linux: its account's settings can raise it.
    Linux,
    /// The MCP connections the account's conversations may hold.
    Connections,
    /// The files this computer may have open at once: agents on it start nothing new.
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWaitReason {
    /// A task it depends on is not merged or closed; one that was discarded or stopped shows
    /// in `tasks` and is 監工's to handle.
    Dependency,
    /// Its member runs as many as its seats, or the person holds it.
    Seat,
    /// Its worker is at a usage limit or unavailable.
    Resting,
    /// This computer, or the account's Linux, has no room for one more run (`short` says which).
    Memory,
    Capacity,
    Paused,
    /// Its worker's account may not use the project's folder, and what it would need is wider
    /// (`wider`): the person gives it.
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewQuestion {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    pub to: CrewQuestionTo,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewQuestionTo {
    Lead,
    /// Only the person can answer it (the member said so, or 監工 passed it on).
    You,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewStop {
    pub reason: CrewStopReason,
    /// What the program or provider said, in one or two lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewStopReason {
    /// Its turn ended without a report or a question, and again after one nudge.
    Quiet,
    /// Its program ended by itself.
    Exited,
    /// The same transient error three times in a row.
    Error,
    /// The provider refuses the request (flagged content, say): the same worker would be
    /// refused again.
    Refused,
    CannotStart,
    ByLead,
    ByYou,
    /// Claude Manager was updated or restarted, or it comes from before the rewrite.
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewOutcome {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewClosed {
    pub how: CrewClosedHow,
    /// With `merged`: the merge on the goal's branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    pub by: TeamActor,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewClosedHow {
    Merged,
    /// Nothing to merge (research, a review), or merged some other way.
    Accepted,
    /// Not merged; its branch stays.
    Kept,
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWorkspace {
    /// A worktree and branch of its own from the goal's branch.
    Own,
    /// The goal's own worktree, for work that changes nothing (research, review).
    Goal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewChanges {
    pub files: u32,
    pub insertions: u32,
    pub deletions: u32,
}

/// Parameters of `crew.tasks`: a project's or one goal's (one of them is needed), newest first;
/// with `closed` the closed ones, else the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTasksQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// A member card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub member: Option<String>,
    /// In the title, the summary or the reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub closed: bool,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
    /// 1–[`MAX_CREW_TASK_PAGE`]; 200 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskPage {
    pub tasks: Vec<CrewTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTaskTarget {
    pub task: String,
}

/// One task, whole (`crew.taskDetail`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskDetail {
    pub task: CrewTask,
    pub spec: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The speed it runs at, when the card or 監工 named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tier: Option<String>,
    /// Its latest report, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub report: Option<String>,
    /// With `closed`, while its worktree is still there: why it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<String>,
    /// The files it changed, at most 200.
    pub files: Vec<crate::team::TeamChangedFile>,
    /// What happened to it, oldest first, at most the latest 200.
    pub history: Vec<CrewEvent>,
}

/// What tasks of before the rewrite left (`crew.oldWorktrees`): their worktrees are cleaned up only
/// once the person agreed, for the project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktrees {
    /// Oldest first, at most [`MAX_CREW_TASK_PAGE`].
    pub tasks: Vec<CrewOldWorktree>,
    pub total: u32,
    /// They are cleaned up in the background, as far as they may be.
    pub is_agreed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktree {
    pub task: String,
    pub title: String,
    /// The name of its folder.
    pub folder: String,
    /// Why it stayed when it was last tried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kept: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewEvent {
    pub at: Timestamp,
    /// Absent: Claude Manager itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<CrewSpeaker>,
    pub what: CrewEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewSpeaker {
    You,
    Lead,
    Member,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewEventKind {
    Created,
    Started,
    Resumed,
    Asked,
    Answered,
    Messaged,
    Note,
    Rested,
    Retried,
    Nudged,
    Stopped,
    Reported,
    Moved,
    Merged,
    MergeConflict,
    Closed,
    /// Closed, yet its worktree stays; the text says why.
    Kept,
}

/// A message to a task (`crew.send`), in any state: a working member reads it at its next step
/// (or at the end of its turn), `interrupt` stops the turn so that it goes in at once; a task
/// that stopped, is done or closed goes on with it in the same conversation; a waiting one gets
/// it when it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendCrewTask {
    pub task: String,
    pub text: String,
    /// Ids of `crew.addImage`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub images: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub interrupt: bool,
}

/// The receipt: what exactly happened to the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewSent {
    pub id: String,
    pub when: CrewDelivery,
    pub state: TeamDeliveryState,
    pub task: CrewTask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDelivery {
    /// The member reads it at its next step.
    NextStep,
    /// Its turn was interrupted for it.
    Interrupts,
    /// This member cannot read while it works: when its turn ends, before it may settle.
    TurnEnd,
    /// It goes on with it now.
    Resumes,
    /// It goes on with it once it has a seat.
    WithStart,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewTask {
    pub task: String,
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewTask {
    pub task: String,
    /// The member card that goes on with it, from its branch.
    pub member: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergeCrewTasks {
    pub tasks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewMerge {
    pub task: CrewTask,
    pub result: CrewMergeResult,
    /// With `conflict`: the files in conflict (at most 50); the goal's branch is as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub files: Vec<String>,
    /// With `refused`: why, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewMergeResult {
    Merged,
    /// It changed nothing: accepted.
    Nothing,
    Conflict,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseCrewTask {
    pub task: String,
    /// `accepted`, `kept` or `discarded`.
    pub how: CrewClosedHow,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn task_ids_are_new_ones_or_a_jobs() {
        assert!(is_crew_task_id("t4k2az"));
        assert!(is_crew_task_id("ta7k2"));
        for id in ["a7k2", "xa7k2", "T4k2az", "../a7", "", "ta7"] {
            assert!(!is_crew_task_id(id), "{id}");
        }
    }

    #[test]
    fn a_message_is_queued_unless_it_interrupts() {
        let sent: SendCrewTask =
            serde_json::from_value(json!({"task": "t4k2az", "text": "hi"})).unwrap();
        assert!(!sent.interrupt);
        assert_eq!(
            serde_json::to_value(&sent).unwrap(),
            json!({"task": "t4k2az", "text": "hi"})
        );
    }

    #[test]
    fn a_reference_is_called_ref_on_the_wire() {
        let query = CrewTasksQuery {
            goal: Some("o1a2b3".into()),
            ..CrewTasksQuery::default()
        };
        assert_eq!(
            serde_json::to_value(query).unwrap(),
            json!({"goal": "o1a2b3"})
        );
    }
}
