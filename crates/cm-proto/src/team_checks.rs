//! Automatic checks and how often the main account is woken (`docs/delegation.md`〈自動驗收與
//! 喚醒〉): each project may name a check command (驗收指令) that runs in a task's worktree
//! after every run; a failure goes back to the same worker by itself, and routine reviews are
//! batched so the main account is not woken for each.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Longest check command, in bytes.
pub const MAX_CHECK_COMMAND_BYTES: usize = 4096;
/// Most of a check's output kept: its end.
pub const MAX_CHECK_OUTPUT_BYTES: usize = 8 * 1024;
pub const DEFAULT_CHECK_TIMEOUT_MINUTES: u32 = 10;
pub const MAX_CHECK_TIMEOUT_MINUTES: u32 = 120;
pub const DEFAULT_CHECK_ROUNDS: u32 = 3;
pub const MAX_CHECK_ROUNDS: u32 = 10;
pub const DEFAULT_DIGEST_MINUTES: u32 = 30;
/// A day.
pub const MAX_DIGEST_MINUTES: u32 = 1440;
pub const DEFAULT_DIGEST_TASKS: u32 = 5;
pub const MAX_DIGEST_TASKS: u32 = 100;

/// One project (repository folder) as one main account's tasks use it: `team.projects`,
/// `team.setProject`. Set only by the person in the app or `cm`; the team tools cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamProject {
    pub instance: InstanceId,
    /// The repository folder, a path on this computer.
    pub folder: String,
    /// 驗收指令: run with `sh -lc` in the task's worktree after each run that reported, in the
    /// worker's Linux (on this computer for an agent there). Exit code 0 passes. None: no
    /// check, the task waits for review at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_command: Option<String>,
    /// 1–[`MAX_CHECK_TIMEOUT_MINUTES`]; [`DEFAULT_CHECK_TIMEOUT_MINUTES`] by default. A check
    /// that runs longer fails.
    pub check_timeout_minutes: u32,
}

/// Parameters of `team.projects`: the projects a main account has settings for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamProjectsQuery {
    /// The main account, by UUID, slot, `claudeN` or name.
    pub instance: String,
}

/// Parameters of `team.setProject`: only the fields given change; an empty command removes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamProject {
    pub instance: String,
    /// A folder shared with the main account.
    pub folder: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_command: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_timeout_minutes: Option<u32>,
}

/// How often a main account's conversations are woken for review, beside its factory switch:
/// `team.reviewPolicy`, `team.setReviewPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReviewPolicy {
    pub instance: InstanceId,
    /// Automatic send-backs of a check failing the same way before the main account is woken
    /// ("needs you"); 1–[`MAX_CHECK_ROUNDS`], [`DEFAULT_CHECK_ROUNDS`] by default. Failing
    /// in different ways, it is woken after twice as many.
    pub check_rounds: u32,
    /// Routine reviews (checks passed, nothing urgent): a conversation is woken for them at
    /// most once this many minutes, with all that waits; 0 wakes it at once.
    pub digest_minutes: u32,
    /// …or as soon as this many tasks wait for routine review.
    pub digest_tasks: u32,
}

/// Parameters of `team.setReviewPolicy`: only the fields given change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamReviewPolicy {
    pub instance: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_rounds: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub digest_minutes: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub digest_tasks: Option<u32>,
}

/// A task marked high-risk wakes the main account as soon as it waits for review. In a team,
/// `low` and `medium` steer dispatch (`docs/team-dispatch.md`): only `low` work may 監工 do
/// itself, and `medium` and `high` work is reviewed by another engine. `normal` is a risk
/// nobody stated, taken as `low` for review and as not `low` for 監工's own work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRisk {
    #[default]
    Normal,
    High,
    Low,
    Medium,
}

impl TeamRisk {
    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

/// Parameters of `team.setRisk`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamRisk {
    pub job: String,
    pub risk: TeamRisk,
}

/// A `check` history entry: the project's check command after a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCheck {
    /// Its id in the project's list; absent for checks from before lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub id: Option<String>,
    pub command: String,
    pub outcome: TeamCheckOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exit_code: Option<i32>,
    /// The end of what it printed (stdout and stderr together), at most
    /// [`MAX_CHECK_OUTPUT_BYTES`].
    pub output: String,
    /// Checks in a row that failed the same way, this one included; 0 when it passed.
    pub streak: u32,
    pub action: TeamCheckAction,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamCheckOutcome {
    Passed,
    Failed,
    TimedOut,
    /// It could not start, or stopped with the task (`output` says why).
    DidNotRun,
}

/// What followed the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamCheckAction {
    /// The task waits for the main account's review (待驗收), batched with routine ones.
    Review,
    /// Sent back to the same worker and conversation with the command and its output.
    SentBack,
    /// It kept failing the same way: the main account is woken now (needs you).
    NeedsYou,
}
