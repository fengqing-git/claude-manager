//! Work in role-based teams: tasks handed to a role, the members as the scheduler sees them,
//! each task's handoff pack (交接包), and what a task's neighbours are doing. See
//! `docs/role-teams.md`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team::{TeamChangedFile, TeamJobState};
use crate::team_orders::{TeamNewTask, TeamWorkerKind};
use crate::team_quota::{TeamHandoverCause, TeamQuotaReading};
use crate::teams::{TeamMemberName, TeamMemberRef};

/// Most progress items in a handoff pack.
pub const MAX_PROGRESS_ITEMS: usize = 64;
/// Most decisions in a handoff pack; the oldest go first.
pub const MAX_DECISIONS: usize = 64;
/// Most open questions in a handoff pack.
pub const MAX_OPEN_QUESTIONS: usize = 32;
/// Longest progress item, decision, reason or question, in characters.
pub const MAX_HANDOFF_ITEM_CHARS: usize = 500;
/// Longest last report kept in a pack, in bytes (head and tail kept).
pub const MAX_PACK_REPORT_BYTES: usize = 8 * 1024;
/// Most tasks of each kind `team.related` lists.
pub const MAX_RELATED_TASKS: usize = 20;

/// Where a task sits in a team (`TeamJob::place`); `None` for a task from before teams that
/// no team took in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobPlace {
    pub team: String,
    /// The role it is handed to; `None` for an old task (`is_legacy`). A task waiting for the
    /// person (`placement.step: needs_owner`) waits in the role its suggestion would fill,
    /// which may have no members or not exist yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    /// The goal whose main conversation handed it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// Its handoff pack's checklist (「第 3／5 步」); `None` before the first checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub progress: Option<TeamProgressCount>,
    /// How many times it changed members.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub handovers: u32,
    /// Made before teams (舊紀錄): read-only once it ends; until then it finishes under the
    /// old rules, with its old main account.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_legacy: bool,
    /// What the task said about its work (`docs/team-dispatch.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub work: Option<crate::TeamWork>,
    /// Where it went and why (派工理由); `None` for tasks from before dispatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub placement: Option<crate::TeamPlacement>,
    /// Its merge, cross review, escalation, what it reviews or integrates
    /// (`docs/team-dispatch.md`〈第 2 階段〉), flattened: `merge`, `review`, `reviews`,
    /// `escalation`, `integrates`, each left out when there is none.
    #[serde(flatten)]
    #[cfg_attr(feature = "ts", ts(flatten))]
    pub flow: crate::TeamJobFlow,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// Done and all items of a handoff pack's checklist; the item under way counts in `total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamProgressCount {
    pub done: u32,
    pub total: u32,
}

/// Parameters of `teams.createTasks`: tasks the person hands to roles from the app. Each task
/// names its `role`; `eligibility` only narrows the role's members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTeamRoleTasks {
    pub team: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// One of the team's folders, or a repository inside one.
    pub folder: String,
    pub tasks: Vec<TeamNewTask>,
}

/// How a member stands, across every team it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorkerState {
    /// Runs tasks (or a main conversation) and has room for none or more.
    Working,
    /// Takes tasks.
    Available,
    /// 5 hours ≥ 90 % or weekly ≥ 95 % used: finishes what it has, takes nothing new.
    NearlyFull,
    /// Its 5-hour window is used up until `until`; its tasks wait for it.
    FiveHourLimit,
    /// Its weekly window is used up until `until`; its tasks went to others.
    WeeklyLimit,
    /// An agent resting after a usage limit or failed starts, until `until`.
    Resting,
    /// Its Claude Code sign-in ended (`InstanceStatus::sign_in_ended`) or it never signed in.
    SignedOut,
    /// The person paused it (`teams.holdWorker`).
    Held,
    /// Cannot run now: its Linux does not start, the agent's program is missing, memory or
    /// MCP connections are full. `problem` says which.
    Unavailable,
}

/// One assignment of a worker, as the member view lists them («程式設計 1／2 · 運維 0／1»).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAssignment {
    pub team: String,
    pub role: String,
    pub concurrency: u32,
    pub running: u32,
}

/// A goal of a team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamGoalRef {
    pub team: String,
    pub goal: String,
}

/// An account or agent that is a member somewhere (`teams.workers` and its event): the 成員
/// page, the board's column heads and the account rows' badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerView {
    pub worker: TeamMemberRef,
    pub name: String,
    pub kind: TeamWorkerKind,
    pub state: TeamWorkerState,
    /// When the state ends, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// Why it cannot run, in plain English, with `unavailable` and `signed_out`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
    /// An account's usage windows, 5-hour first; empty for agents and before any reading.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamQuotaReading>>"))]
    pub windows: Vec<TeamQuotaReading>,
    /// Its own cap on everything it runs at once: an account's `task_limit` (`None`: no cap
    /// but its assignments), an agent's `concurrency`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
    /// Its tasks running now (starting, working, pausing), in every team.
    pub running: Vec<String>,
    /// The goals whose main conversation it runs now (an account in a 監工 role), by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub goals: Vec<String>,
    /// The same goals with their teams.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamGoalRef>>"))]
    pub leading: Vec<TeamGoalRef>,
    /// Every role it is in, team by team in the teams' order.
    pub assignments: Vec<TeamAssignment>,
    /// Usage left as the scheduler scores it; agents' estimated from their recent limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub quota: Option<crate::TeamQuotaEstimate>,
}

/// Parameters of `teams.holdWorker` (暫停這位成員): a held member takes no new task in any
/// team, and its running tasks pause as their step ends and go to the next member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldTeamWorker {
    pub worker: TeamMemberRef,
    pub is_held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamProgressState {
    Done,
    Doing,
    Todo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamProgressItem {
    pub text: String,
    pub state: TeamProgressState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamDecision {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub why: Option<String>,
}

/// Where a pack's working memory came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamHandoffSource {
    /// The member's own `checkpoint` calls.
    Checkpoint,
    /// Claude Manager read it from the member's output (its to-do list and reports): agents
    /// without tools.
    Derived,
}

/// A task's handoff pack (交接包): everything a member that takes the task over needs, kept on
/// this computer and never holding secrets (lines that look like one are left out).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamHandoff {
    pub job: String,
    /// The task's title; its full text and criteria are the task's own.
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub criteria: Option<String>,
    pub progress: Vec<TeamProgressItem>,
    pub decisions: Vec<TeamDecision>,
    pub open_questions: Vec<String>,
    /// Changed on the branch since it started, as `git` last said.
    pub files: Vec<TeamChangedFile>,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
    /// The start of the latest report, at most [`MAX_PACK_REPORT_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_report: Option<String>,
    /// The conversation a member of `session_kind` can take up with `--resume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session_kind: Option<TeamWorkerKind>,
    pub source: TeamHandoffSource,
    /// Goes up with every change.
    pub revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_by: Option<TeamMemberName>,
}

/// One stretch of a task on one member (執行者), for the task's detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamExecutor {
    pub worker: TeamMemberName,
    pub from: Timestamp,
    /// `None` while it is still the task's member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub to: Option<Timestamp>,
    /// The checklist items (1-based positions) it finished.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<u32>>"))]
    pub steps: Vec<u32>,
    /// Why it left the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub left_because: Option<TeamHandoverCause>,
    /// How long the next member took to be under way, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub handover_ms: Option<u64>,
    /// Its conversation went on with the next member.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub context_kept: bool,
}

/// Result of `team.handoff`: the pack, who worked on the task, and who takes it next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamHandoffView {
    pub handoff: TeamHandoff,
    pub executors: Vec<TeamExecutor>,
    /// The member the task would go to next (下一位備援), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<TeamMemberName>,
}

/// Another task as a member sees it from its own (`team.related` and the `team_status` tool).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRelatedTask {
    pub job: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    pub state: TeamJobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub step: Option<String>,
    /// When a waiting task goes on, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// Folders both tasks changed (at most 5, relative to the repository).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub shared_paths: Vec<String>,
    /// The start of its report, for upstream tasks that reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
}

/// Result of `team.related` (其他角色現在): what touches a task, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRelated {
    pub job: String,
    /// Unfinished tasks of the team in the same repository, those changing the same folders
    /// first.
    pub same_folder: Vec<TeamRelatedTask>,
    /// Tasks that wait for this one (they depend on it).
    pub waiting_on_me: Vec<TeamRelatedTask>,
    /// The tasks this one depends on, with what they reported.
    pub upstream: Vec<TeamRelatedTask>,
}
