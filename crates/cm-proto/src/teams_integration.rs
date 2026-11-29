//! A goal's integration branch (整合分支) and its merge queue (`docs/team-dispatch.md`〈整合分支
//! 與合併佇列〉): every task of a goal that is accepted is merged, one at a time, into
//! `cm/goal/<goal>` of its repository; a conflict becomes an integration task; once nothing is
//! left the final checks run; only the person merges the branch into the folder's own branch
//! (`teams.landGoal`). Nothing is ever pushed.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TeamCheckOutcome;
use crate::teams_checks::TeamCheckWhen;

/// Integration branches are `cm/goal/<goal id>`: task branches are `cm/<member>/<task id>`, and a
/// goal id starts with `o` where a task id starts with `t`, so the two never meet.
pub const INTEGRATION_BRANCH_PREFIX: &str = "cm/goal/";
/// Most conflicting files a merge item or a refusal lists.
pub const MAX_CONFLICT_FILES: usize = 50;
/// Longest file name kept in such a list, in characters.
pub const MAX_CONFLICT_FILE_CHARS: usize = 400;
/// Most of one check's output an integration keeps: its end.
pub const MAX_CHECK_RESULT_OUTPUT_BYTES: usize = 2 * 1024;
/// Integration tasks one merge item may get (a conflict or a failed merge check each) before it
/// stops as `failed` and 監工 is told.
pub const MAX_INTEGRATION_ROUNDS: u32 = 3;
/// Final checks that may fail in a row, each answered by a debugging task, before Claude
/// Manager hands out no more and 監工 asks the user (escalation level 4).
pub const MAX_FINAL_ROUNDS: u32 = 3;
/// Longest note of a merge item or an integration, in characters.
pub const MAX_MERGE_NOTE_CHARS: usize = 500;

/// The integration branch of `goal`.
pub fn integration_branch(goal: &str) -> String {
    format!("{INTEGRATION_BRANCH_PREFIX}{goal}")
}

/// One goal's integration branch in one repository: `teams.integrations`, the
/// `teams.integration` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamIntegration {
    pub team: String,
    pub goal: String,
    /// The repository folder, a path on this computer.
    pub repository: String,
    /// `cm/goal/<goal>`.
    pub branch: String,
    /// The commit it started from: the work branch's when the goal's first task started.
    pub base: String,
    /// The branch's commit now; every merge and fast-forward moves it, only ever forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub head: Option<String>,
    /// The branch the folder was on when it started (`main`): what 「合併到 <分支>」 lands in,
    /// and whose new commits (監工's own small work, the person's) are brought in before each
    /// merge. `None` when the folder was on no branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub work_branch: Option<String>,
    /// The work branch's commit last brought in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub synced: Option<String>,
    /// The worktree the merge and final checks run in, a path on this computer, while it exists
    /// (`.claude/worktrees/cm-goal-<goal>`). Merging itself needs none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worktree: Option<String>,
    pub state: TeamIntegrationState,
    /// Why the queue cannot go on by itself, when something outside it stops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<TeamIntegrationProblem>,
    /// With `problem`: what git or Claude Manager said, in English, at most
    /// [`MAX_MERGE_NOTE_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// The goal's accepted tasks in this repository, in queue order (accepted first, first).
    #[serde(default)]
    pub items: Vec<TeamMergeItem>,
    /// The latest merge or final checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_check: Option<TeamIntegrationCheck>,
    /// Final checks that failed in a row, each answered by a debugging task.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub final_rounds: u32,
    /// The latest time the person merged it into the work branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub landed: Option<TeamLanding>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// Where an integration branch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamIntegrationState {
    /// Nothing runs: no task waits to be merged, or what waits waits on `problem`.
    Idle,
    /// Git merges a task (or brings in the work branch's new commits).
    Merging,
    /// The merge checks of a merge, or the final checks, run (`lastCheck` once they end).
    Checking,
    /// A task stopped on a conflict or a failed merge check: its integration task resolves
    /// it, and no other task is merged until then.
    Conflict,
    /// Every accepted task is merged, nothing of the goal is open, and the final checks passed
    /// at `head` (or the project has none). The person may land it.
    Passed,
    /// The final checks failed at `head`: a debugging task is out, or `finalRounds` ran out.
    Failed,
    /// The person merged it into the work branch (`landed`); new work starts the next round.
    Landed,
}

/// What stops an integration branch from going on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamIntegrationProblem {
    /// No account of the team can change the repository's folder, so git has nowhere to run.
    NoGitAccount,
    /// Git could not make (or move) the worktree the checks run in; `note` says why.
    WorktreeFailed,
    /// The work branch's new commits conflict with the integration branch: tasks start without
    /// them, and landing needs the conflict resolved first. `note` lists the files.
    SyncConflict,
    /// Git refused something else (an old git, a broken repository); `note` says what.
    GitFailed,
}

/// One accepted task in its goal's merge queue (`TeamIntegration::items`,
/// `TeamJobPlace::merge`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMergeItem {
    pub job: String,
    pub state: TeamMergeState,
    /// The task branch's commit that was accepted: what is merged, never what came later.
    pub commit: String,
    /// When it was accepted (queued); the queue's order.
    pub queued_at: Timestamp,
    /// When its state last changed.
    pub at: Timestamp,
    /// With `conflict`: the files git could not merge, at most [`MAX_CONFLICT_FILES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub conflict_files: Vec<String>,
    /// With `conflict` or `check_failed`: the integration task that resolves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub integration_job: Option<String>,
    /// Integration tasks it had, at most [`MAX_INTEGRATION_ROUNDS`].
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub rounds: u32,
    /// With `merged`: the integration branch's commit that brought it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub merge_commit: Option<String>,
    /// With `failed`: why, in English, at most [`MAX_MERGE_NOTE_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
}

/// Where one task stands in its goal's merge queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamMergeState {
    /// Waits for its turn: after the tasks accepted before it, and after its dependencies.
    Queued,
    Merging,
    /// Merged as a commit not yet on the branch, while the merge checks run.
    Checking,
    /// On the integration branch.
    Merged,
    /// Git could not merge it: an integration task resolves it.
    Conflict,
    /// A merge check failed on it: an integration task makes it pass.
    CheckFailed,
    /// It cannot be merged as it is (`note`): its commit is gone, git refused, or its
    /// integration tasks ran out. Waits for `teams.retryMerge`, and holds the final checks.
    Failed,
}

impl TeamMergeState {
    /// Not on the integration branch yet: tasks that depend on it wait, and it keeps its areas.
    pub fn is_pending(self) -> bool {
        self != Self::Merged
    }

    /// Stops the queue until its integration task is accepted.
    pub fn is_blocking(self) -> bool {
        matches!(self, Self::Conflict | Self::CheckFailed)
    }
}

/// Merge or final checks that ran on an integration branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamIntegrationCheck {
    pub when: TeamCheckWhen,
    /// The commit checked.
    pub commit: String,
    /// `passed` when every check passed (or none was set), else the first that did not.
    pub outcome: TeamCheckOutcome,
    /// In the project's order; the run stops at the first failure.
    #[serde(default)]
    pub results: Vec<TeamCheckResult>,
    /// With `when: merge`: the task whose merge was checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub job: Option<String>,
    pub at: Timestamp,
}

/// One check of a project's list, run once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCheckResult {
    /// Its id in the project's list.
    pub id: String,
    pub outcome: TeamCheckOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exit_code: Option<i32>,
    /// The end of what it printed, at most [`MAX_CHECK_RESULT_OUTPUT_BYTES`].
    #[serde(default)]
    pub output: String,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

/// The person merged an integration branch into the work branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamLanding {
    /// The branch it went into.
    pub into: String,
    /// The integration branch's commit that landed.
    pub commit: String,
    /// The work branch only moved forward; else a merge commit was made.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_fast_forward: bool,
    pub at: Timestamp,
}

/// Parameters of `teams.landGoal`: merge the goal's integration branch of `repository` into
/// the branch its folder is on. Only the person, from the app; never pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LandTeamGoal {
    pub goal: String,
    /// `TeamIntegration::repository`.
    pub repository: String,
}

/// What an integration task brings in (`TeamJobPlace::integrates`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamIntegrates {
    /// The task whose merge stopped.
    pub job: String,
    /// That task's accepted commit, which this task merges.
    pub commit: String,
    pub cause: TeamIntegrateCause,
    /// 1 for the item's first integration task.
    pub round: u32,
}

/// Why an integration task was handed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamIntegrateCause {
    Conflict,
    CheckFailed,
}

/// A `merge` history entry: what merging the task into its goal's integration branch did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMergeRecord {
    /// `merged`, `conflict`, `check_failed` or `failed`.
    pub outcome: TeamMergeState,
    /// The integration branch.
    pub branch: String,
    /// The task's commit.
    pub commit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub merge_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub conflict_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub integration_job: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    pub at: Timestamp,
}

#[cfg(test)]
#[path = "teams_integration_tests.rs"]
mod tests;
