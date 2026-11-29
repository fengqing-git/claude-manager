//! Account collaboration: a main account hands tasks to the accounts it may delegate to.
//! See `docs/delegation.md`.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team_orders::{TeamEligibility, TeamPriority, TeamWaiting};
use crate::team_questions::TeamQuestion;

/// Result of `team.get` and `team.set`, and the `team.changed` event: whether an account
/// may hand tasks to others, and to which.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamSettings {
    pub instance: InstanceId,
    pub enabled: bool,
    /// Accounts it may hand tasks to, in the order the user listed them.
    pub helpers: Vec<InstanceId>,
    /// Agents on this computer it may hand tasks to (`HostAgent::id`).
    #[serde(default)]
    pub agents: Vec<String>,
    /// The factory switch (開工／暫停, `team.setFactory`): while off, no waiting task starts and
    /// nothing is reviewed in the background; running tasks go on.
    #[serde(default = "yes")]
    pub factory_running: bool,
}

fn yes() -> bool {
    true
}

/// Parameters of `team.set`; `helpers` replaces the whole list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeam {
    /// The main account, by UUID, slot, `claudeN`, or name.
    pub instance: String,
    pub enabled: bool,
    pub helpers: Vec<InstanceId>,
    #[serde(default)]
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamJobState {
    /// Waiting for a worker with room (待完成); see `TeamJob::waiting`.
    Queued,
    /// Starting the helper's Linux or preparing its branch.
    Starting,
    Working,
    /// Asked to pause; stops when the current step ends.
    Pausing,
    Paused,
    /// The worker reported; the main account reviews it (待驗收).
    Review,
    /// Sent back with feedback (需修改): waits for its own worker, then continues the same
    /// conversation.
    ChangesRequested,
    /// The worker asked a question (`TeamJob::question`, 待回答) and stopped; its slot is
    /// free. Once answered it waits for the same worker again, at the head of its priority.
    WaitingAnswer,
    /// Accepted (已完成). Tasks from before work orders also finished here, unreviewed.
    Done,
    Failed,
    Cancelled,
}

/// One task handed from `leader` to `helper`; the `team.job` event carries it whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJob {
    /// Short and unique among this computer's tasks, such as `t7k2`.
    pub id: String,
    pub leader: InstanceId,
    /// Sequential per main account; shown as `T-0001`.
    #[serde(default)]
    pub number: u32,
    #[serde(default)]
    pub priority: TeamPriority,
    /// Orders waiting tasks of one priority, lowest first; new tasks go last, tasks sent back
    /// or paused for an urgent one go first.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub rank: i64,
    /// Who may do it; anyone the main account lists when empty.
    #[serde(default, skip_serializing_if = "TeamEligibility::is_anyone")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<TeamEligibility>"))]
    pub eligibility: TeamEligibility,
    /// Tasks (ids) that must be accepted before it starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub depends_on: Vec<String>,
    /// Why a waiting task has not started; `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub waiting: Option<TeamWaiting>,
    /// The repository folder it works in, a path on this computer.
    #[serde(default)]
    pub folder: String,
    /// The commit its branch started from; before it starts, what it will start from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
    /// How many times it was sent back.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub round: u32,
    /// A background acceptance run of its conversation is reviewing it now (驗收中).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub reviewing: bool,
    /// Cancelled while it ran (取消中): it stops as its current step ends, and is then
    /// `cancelled`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub cancelling: bool,
    /// The worker's open question, while the task is `waiting_answer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub question: Option<TeamQuestion>,
    /// `high`: its review wakes the main account at once (`team.setRisk`).
    #[serde(default, skip_serializing_if = "crate::TeamRisk::is_normal")]
    #[cfg_attr(feature = "ts", ts(as = "Option<crate::TeamRisk>", optional))]
    pub risk: crate::TeamRisk,
    /// The account doing the task; `None` when an agent on this computer does it, or before a
    /// waiting task is given to someone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    /// The agent on this computer doing the task (`HostAgent::id`); `None` for an account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
    /// The account's or the agent's name as it was when the task started; empty before.
    pub helper_name: String,
    pub title: String,
    pub state: TeamJobState,
    /// The helper's branch, such as `cm/lucky/t7k2`; empty until it first starts.
    pub branch: String,
    /// The helper's worktree, a path on this computer; empty until it first starts.
    pub worktree: String,
    /// The model the helper's Claude Code reported; `None` until it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// The latest step in one line, such as `Edit src/app.ts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub step: Option<String>,
    /// The start of the helper's report once it finished, at most 2,000 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// Why it failed or paused before finishing a step, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// What `note` is about, for clients that offer the fix (sign in, share the folder…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note_kind: Option<TeamNoteKind>,
    /// While it waits to make its worktree (`note_kind: worktree_queued`): where it is in line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree_queue: Option<TeamWorktreeQueue>,
    /// Files changed on the branch since it started; `None` until known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub changed_files: Option<u32>,
    /// The helper's Claude Code conversation, once it started; lets the helper take over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    /// The worktree was removed with `team.clean`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub cleaned: bool,
    /// The main account's conversation (its Claude Code session id) the task was handed out
    /// in, once the app said which (`team.adopt`): the task's parent, where its notifications
    /// go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub conversation: Option<String>,
    /// That conversation is in Claude Desktop (桌面版) in the main account's Linux, where
    /// Claude Manager cannot type: its news goes with the conversation's next team call.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub from_desktop: bool,
    /// Where it sits in a role-based team (`docs/role-teams.md`); `None` for an old task no
    /// team took in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub place: Option<crate::teams_work::TeamJobPlace>,
    /// When the latest run started (boot and branch preparation included); `None` before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub run_started_at: Option<Timestamp>,
    /// When the latest run ended; `None` while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub run_ended_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What a task's `note` is about. `waiting` says why a queued task has not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamNoteKind {
    /// Where a new task starts from.
    Starting,
    /// Its branch name was taken, so it uses another.
    BranchTaken,
    InvalidFolder,
    /// The worker account's Linux did not start.
    HelperDidNotStart,
    BranchFailed,
    /// The repository is not shared with the worker account.
    FolderNotShared,
    /// The worker account may only read the repository.
    FolderReadOnly,
    ClaudeDidNotStart,
    BranchUnread,
    PausedBeforeStart,
    TimedOut,
    StoppedWhileRunning,
    StoppedBeforeStart,
    NoConversation,
    /// Paused by the person or the main account.
    Paused,
    /// The worker account's Claude Code is not signed in.
    SignedOut,
    UsageLimit,
    ReportedError,
    /// The worker account's Linux stopped while it worked.
    HelperStopped,
    NoReport,
    AgentDidNotStart,
    AgentSignedOut,
    AgentUsageLimit,
    AgentModelRefused,
    AgentReportedError,
    AgentNoReport,
    AgentNoConversation,
    /// The Git guard moved the worktree's `.git` file aside.
    GitGuardMoved,
    /// Paused for an urgent task; it goes on by itself.
    Yielded,
    /// Claude Manager stopped while it ran; it goes on by itself.
    Requeued,
    /// It failed as it started for a reason that tends to pass; tried again by itself.
    Retrying,
    /// Its worker's run ended under it; it goes on by itself.
    Interrupted,
    /// Tried again by itself until the tries ran out; the person decides.
    GaveUp,
    /// The worker gave no sign of life between steps; its run was stopped.
    Unresponsive,
    /// The worker reported, then its program ended with an error; the report stands.
    ErrorAfterReport,
    /// The worker is out of its usage quota; the task waits for a worker.
    LimitWait,
    /// The worker account's Linux has no disk space left.
    DiskFull,
    /// This computer has no disk space left, for an agent on it.
    AgentDiskFull,
    /// It waits for its turn to make its worktree (排隊中); `TeamJob::worktree_queue` says
    /// where it is in line.
    WorktreeQueued,
    /// A clean-up of its worktree did not finish while the worktree's files were set aside;
    /// the note says where they are.
    FilesSetAside,
    /// Two members could not get it accepted (escalation level 3): 監工 splits or rewrites it.
    Escalated,
    /// Accepted, but its merge into the goal's integration branch stopped on a conflict or a
    /// failed merge check; an integration task resolves it (`place.merge`).
    MergeConflict,
}

/// A task still `starting` that waits for its turn to make its worktree: one at a time per
/// repository, and a few at once across all of them (`docs/delegation.md`〈建立 worktree〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWorktreeQueue {
    pub reason: TeamWorktreeWait,
    /// Worktrees to be made before its own: with `repository`, the one being made in its
    /// repository and those waiting there before it; with `capacity`, those being made and
    /// every one waiting before it.
    pub ahead: u32,
}

/// What a task waiting for its worktree waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorktreeWait {
    /// Another task's worktree in the same repository is being made.
    Repository,
    /// As many worktrees as may be made at once are being made, in any repositories.
    Capacity,
}

/// Names one task for `team.pause`, `team.resume`, `team.retry` and `team.cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamJobTarget {
    pub job: String,
}

/// Parameters of `team.reply`: a follow-up the user sends the helper from the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplyToTeamJob {
    pub job: String,
    pub message: String,
}

/// Parameters of `team.clean`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanTeamJob {
    pub job: String,
    /// Also delete the branch.
    #[serde(default)]
    pub delete_branch: bool,
    /// Delete the branch even though the leader's current branch does not contain it.
    #[serde(default)]
    pub force: bool,
}

/// Most tasks one `team.delete` names.
pub const MAX_DELETED_JOBS: usize = 500;

/// Parameters of `team.delete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteTeamJobs {
    /// At most [`MAX_DELETED_JOBS`].
    pub jobs: Vec<String>,
    /// Cancel a running task first and wait for it to stop; without it a running task is
    /// refused.
    #[serde(default)]
    pub cancel: bool,
    /// Also remove the worktree and branch, by `team.clean`'s rules; without it they stay.
    #[serde(default)]
    pub clean: bool,
    /// With `clean`: drop changes that are not committed and commits that are not merged.
    #[serde(default)]
    pub force: bool,
}

/// Result of `team.delete`: each task is deleted or refused on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamDeleted {
    pub deleted: Vec<String>,
    pub refused: Vec<TeamDeleteRefusal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamDeleteRefusal {
    pub job: String,
    pub reason: TeamDeleteReason,
    /// With `needs_force`: what cleaning up would lose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub loss: Option<TeamWorkLoss>,
    /// The reason in plain words, in English.
    pub message: String,
}

/// What cleaning up a task's worktree and branch would lose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorkLoss {
    /// Changes in the worktree that are not committed.
    Uncommitted,
    /// Commits on the branch the main account's current branch does not contain.
    Unmerged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamDeleteReason {
    NotFound,
    /// It runs, and `cancel` was not set.
    Running,
    /// It was cancelled and has not stopped yet.
    Stopping,
    /// Cleaning up would drop uncommitted changes or unmerged commits: ask again with `force`.
    NeedsForce,
    /// The worktree or branch could not be removed; the task was kept.
    CleanFailed,
}

/// Result of `team.report`: everything the helper handed back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobReport {
    pub job: String,
    /// The helper's final message in Markdown; empty until it finished a run.
    pub report: String,
    pub diff_stat: String,
    /// `<short sha> <subject>`, oldest first.
    pub commits: Vec<String>,
    /// `git status --porcelain` lines left in the worktree.
    pub uncommitted: Vec<String>,
    pub files: Vec<TeamChangedFile>,
}

/// One file changed on the branch since the task started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamChangedFile {
    /// Relative to the repository.
    pub path: String,
    /// `None` for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum HostAgentKind {
    Codex,
    ClaudeCode,
    Gemini,
    /// Google Antigravity's CLI, `agy`.
    Antigravity,
    /// A program the user names, given the task on stdin.
    Custom,
    /// An agent CLI from Claude Manager's catalog (`team.agentCatalog`), named by the agent's
    /// `cli`: it runs in the CLI's own unattended mode and reports in plain text.
    Cli,
}

/// An agent CLI Claude Manager knows how to run unattended (`team.agentCatalog`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentCli {
    /// Stable, such as `opencode`.
    pub id: String,
    /// The product's own name, the same in every language.
    pub name: String,
}

/// An agent on this computer that main accounts may hand tasks to. It runs as the user,
/// without asking and without a sandbox (`docs/delegation.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostAgent {
    /// Short and stable, such as `a7k2`.
    pub id: String,
    pub name: String,
    pub kind: HostAgentKind,
    /// Which catalog CLI a `cli` agent is; `None` for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<AgentCli>,
    /// The program's absolute path on this computer.
    pub program: String,
    /// Fixed arguments; only for `custom`.
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    /// Reasoning effort passed to the agent (`codex` and `claude_code` only); `None` uses the
    /// agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// Tasks it may run at once; at least 1, no upper limit.
    pub concurrency: u32,
    /// What `--version` printed the last time it was checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    /// Why it cannot run now, in plain words; `None` when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
}

/// Parameters of `team.addAgent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewHostAgent {
    pub name: String,
    pub kind: HostAgentKind,
    /// The catalog id (`AgentCli::id`) of a `cli` agent; only for that kind.
    #[serde(default)]
    pub cli: Option<String>,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default = "one")]
    pub concurrency: u32,
}

/// Parameters of `team.updateAgent`; replaces every field but the id and kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateHostAgent {
    pub agent: String,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    pub concurrency: u32,
}

/// Names one agent for `team.removeAgent` and `team.checkAgent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostAgentTarget {
    pub agent: String,
}

/// An agent program found on this computer's `PATH` (`team.detectAgents`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DetectedHostAgent {
    pub kind: HostAgentKind,
    /// Which catalog CLI it is, for `cli`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cli: Option<AgentCli>,
    pub program: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
}

fn one() -> u32 {
    1
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

/// One model an agent offers, read from the agent itself (`team.agentOptions`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentModel {
    /// What the agent takes as its model setting.
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
    /// Reasoning efforts this model accepts, in the agent's order; empty when it takes none.
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_effort: Option<String>,
    /// The model the agent uses when none is set.
    pub is_default: bool,
}

/// Result of `team.agentOptions`: the models an agent offers right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentOptions {
    pub models: Vec<AgentModel>,
    /// Why the list could not be read, in plain words; `models` is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
}

/// Parameters of `team.agentOptions`; works before the agent is registered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentOptionsQuery {
    pub kind: HostAgentKind,
    pub program: String,
    /// Ask the agent again instead of using the last answer.
    #[serde(default)]
    pub refresh: bool,
}

#[cfg(test)]
#[path = "team_tests.rs"]
mod tests;
