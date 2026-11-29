//! Automatic dispatch in role-based teams (`docs/team-dispatch.md`): the kinds of work, what a
//! task says about itself, a team's dispatch policy (調度), and why a task went where it did.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::teams::TeamMemberName;

/// Most areas (folders or modules) one task names.
pub const MAX_WORK_AREAS: usize = 16;
/// Longest area, in bytes: a path relative to the repository.
pub const MAX_WORK_AREA_BYTES: usize = 200;
/// Most checks one task asks for, from its project's allowed checks.
pub const MAX_TASK_CHECKS: usize = 8;
/// Longest check id, in characters.
pub const MAX_CHECK_ID_CHARS: usize = 32;
/// Most tasks one task says it never conflicts with (`noConflictWith`).
pub const MAX_NO_CONFLICT: usize = 16;
/// Longest milestone name, in characters.
pub const MAX_MILESTONE_CHARS: usize = 80;
/// Longest estimate a task may give, in minutes (a week).
pub const MAX_ESTIMATE_MINUTES: u32 = 7 * 24 * 60;
/// Most factors a placement's reason lists.
pub const MAX_PLACEMENT_FACTORS: usize = 4;
/// The most minutes of work 監工 may take on itself, whatever the policy says.
pub const MAX_LEAD_SELF_MINUTES: u32 = 60;
pub const DEFAULT_LEAD_SELF_MINUTES: u32 = 10;
/// Highest team-wide cap on running tasks.
pub const MAX_TEAM_RUNNING: u32 = 1024;
/// How long a waiting task stays in a role that has no members before it is routed again.
pub const REROUTE_AFTER_MINUTES: u32 = 10;
/// Highest daily budget of a team's task runs, in hours (phase 3).
pub const MAX_DAILY_RUN_HOURS: u32 = 1000;
/// Highest number of tasks 監工 may hand out in one goal (phase 3).
pub const MAX_GOAL_TASKS: u32 = 2000;

/// A kind of work. Roles cover kinds; workers are strong at kinds. The vocabulary is fixed:
/// the scheduler, 監工's tools and the app all use these words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    /// Algorithms and hard logic (演算法).
    Algorithm,
    /// Making things faster or lighter (效能).
    Performance,
    /// Servers, services, storage, APIs (後端).
    Backend,
    /// Native, low-level and platform code: codecs, drivers, OS frameworks (系統).
    Systems,
    /// Application code of a user interface (前端).
    Frontend,
    /// Visual and interaction design (介面設計).
    UiDesign,
    /// Structure, interfaces between parts, technical decisions (架構).
    Architecture,
    /// Requirements, specs, plans (規劃).
    Planning,
    /// Writing and running tests (測試).
    Testing,
    /// Checking finished work against its criteria, end to end (驗收).
    Acceptance,
    /// Reviewing someone else's change (審查).
    Review,
    /// Finding and fixing a known fault (除錯).
    Debugging,
    /// Documentation (文件).
    Docs,
    /// Builds, packaging, signing, releases, deployment (運維).
    Devops,
    /// Finding things out: reading, comparing, summarising (調研).
    Research,
    /// Data wrangling and analysis (資料).
    Data,
    /// Small edits and housekeeping (雜務).
    Chores,
    /// Much repetitive work of the same shape (大量重複).
    Bulk,
    /// Reading very long material (長文件).
    LongContext,
}

impl WorkKind {
    pub const ALL: [Self; 19] = [
        Self::Algorithm,
        Self::Performance,
        Self::Backend,
        Self::Systems,
        Self::Frontend,
        Self::UiDesign,
        Self::Architecture,
        Self::Planning,
        Self::Testing,
        Self::Acceptance,
        Self::Review,
        Self::Debugging,
        Self::Docs,
        Self::Devops,
        Self::Research,
        Self::Data,
        Self::Chores,
        Self::Bulk,
        Self::LongContext,
    ];

    /// The kinds a role covering them may take this kind's work when no role covers it, closest
    /// first (fallback step 2, `docs/team-dispatch.md`〈遞補〉).
    pub fn related(self) -> &'static [Self] {
        match self {
            Self::Algorithm => &[Self::Performance, Self::Backend, Self::Systems],
            Self::Performance => &[Self::Algorithm, Self::Systems, Self::Backend],
            Self::Backend => &[Self::Systems, Self::Algorithm, Self::Data, Self::Frontend],
            Self::Systems => &[Self::Backend, Self::Performance, Self::Devops],
            Self::Frontend => &[Self::UiDesign, Self::Backend],
            Self::UiDesign => &[Self::Frontend],
            Self::Architecture => &[Self::Backend, Self::Systems, Self::Planning],
            Self::Planning => &[Self::Research, Self::Architecture, Self::Docs],
            Self::Testing => &[Self::Acceptance, Self::Debugging, Self::Review],
            Self::Acceptance => &[Self::Testing, Self::Review],
            Self::Review => &[Self::Testing, Self::Debugging, Self::Architecture],
            Self::Debugging => &[Self::Testing, Self::Backend, Self::Systems, Self::Frontend],
            Self::Docs => &[Self::Chores, Self::Research, Self::Planning],
            Self::Devops => &[Self::Systems, Self::Backend],
            Self::Research => &[Self::LongContext, Self::Planning, Self::Docs],
            Self::Data => &[Self::Backend, Self::Research, Self::Bulk],
            Self::Chores => &[Self::Bulk, Self::Frontend, Self::Backend, Self::Docs],
            Self::Bulk => &[Self::Chores, Self::Data],
            Self::LongContext => &[Self::Research, Self::Docs],
        }
    }
}

/// How big a task is: about an hour of one member's work is `medium`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TaskSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// Where a task's result must work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TaskPlatform {
    #[default]
    Any,
    Linux,
    Mac,
    Windows,
    /// Written once, checked on both (the acceptance matrix, phase 3).
    LinuxAndMac,
}

/// One platform a worker runs on or can build and test for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WorkPlatform {
    Linux,
    Mac,
    Windows,
}

/// How much a worker's runs cost: money for an API, usage for a subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CostTier {
    Low,
    Medium,
    High,
}

/// The team's choice between cost and quality (省錢、平衡、品質優先).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CostPreference {
    Saving,
    #[default]
    Balanced,
    Quality,
}

/// Which tasks another engine reviews before 監工 does (phase 2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrossReview {
    Off,
    /// Medium or high risk, or large.
    #[default]
    RiskyOrLarge,
    All,
}

/// The AI behind a worker. Accounts and Claude Code agents are `claude`; catalog CLIs and
/// custom programs are `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WorkerEngine {
    Claude,
    Codex,
    Gemini,
    Antigravity,
    Other,
}

impl WorkerEngine {
    pub fn of(kind: crate::TeamWorkerKind) -> Self {
        use crate::TeamWorkerKind as Kind;
        match kind {
            Kind::Account | Kind::ClaudeCode => Self::Claude,
            Kind::Codex => Self::Codex,
            Kind::Gemini => Self::Gemini,
            Kind::Antigravity => Self::Antigravity,
            Kind::Custom | Kind::Cli => Self::Other,
        }
    }
}

/// A team's dispatch policy (團隊檔案 › 調度). Every field has the owner's default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamDispatchPolicy {
    #[serde(default)]
    pub cost: CostPreference,
    /// A member of another role with room may take work no role covers (fallback step 3).
    #[serde(default = "yes")]
    pub allow_borrowing: bool,
    #[serde(default)]
    pub cross_review: CrossReview,
    /// 監工 may do small, low-risk work itself when no member can take it (fallback step 4).
    #[serde(default = "yes")]
    pub lead_does_small: bool,
    /// The longest such work, in minutes, 1–[`MAX_LEAD_SELF_MINUTES`].
    #[serde(default = "lead_minutes")]
    pub lead_max_minutes: u32,
    /// At most this many of the team's tasks run at once; `None`: only the assignments' and
    /// accounts' own limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub max_running: Option<u32>,
    /// Hours the team's task runs may add up to each day, counted from this computer's local
    /// midnight, 1–[`MAX_DAILY_RUN_HOURS`]; once used, no run starts until the next midnight
    /// (`budget_reached`). `None`: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub daily_run_hours: Option<u32>,
    /// Tasks 監工 may hand out in one goal, 1–[`MAX_GOAL_TASKS`]; Claude Manager's own tasks
    /// (integration, review, debugging) do not count. `None`: no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal_max_tasks: Option<u32>,
}

impl Default for TeamDispatchPolicy {
    fn default() -> Self {
        Self {
            cost: CostPreference::Balanced,
            allow_borrowing: true,
            cross_review: CrossReview::RiskyOrLarge,
            lead_does_small: true,
            lead_max_minutes: DEFAULT_LEAD_SELF_MINUTES,
            max_running: None,
            daily_run_hours: None,
            goal_max_tasks: None,
        }
    }
}

fn yes() -> bool {
    true
}

fn lead_minutes() -> u32 {
    DEFAULT_LEAD_SELF_MINUTES
}

/// Parameters of `teams.setDispatchPolicy`: only the fields given change. `maxRunning`,
/// `dailyRunHours` and `goalMaxTasks` of 0 remove that limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamDispatchPolicy {
    pub team: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cost: Option<CostPreference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub allow_borrowing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cross_review: Option<CrossReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead_does_small: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead_max_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub max_running: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub daily_run_hours: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal_max_tasks: Option<u32>,
}

/// Parameters of `teams.setRoleKinds`: the kinds a role covers, in order (its main kind
/// first). `None` returns a preset role to its preset's kinds and leaves a role the person
/// added with none. Refused for 監工.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamRoleKinds {
    pub team: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kinds: Option<Vec<WorkKind>>,
}

/// What a task says about its work, for routing and scoring. Every field may be left out;
/// a task without a kind keeps the order of members it had before dispatch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamWork {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<WorkKind>,
    /// `medium` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub size: Option<TaskSize>,
    /// `any` when left out. From phase 3 on only members that can build and test there take it
    /// (`docs/team-dispatch.md`〈平台〉).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub platform: Option<TaskPlatform>,
    /// Folders or modules it will change, relative to the repository (`src/codec`), at most
    /// [`MAX_WORK_AREAS`]; tasks that overlap never run at once from phase 2 on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub areas: Vec<String>,
    /// Only workers of this engine may do it (「這題一定要給 Codex」).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<WorkerEngine>,
    /// Ids of the project's checks to run after each of its reports instead of those marked
    /// `when: task`, at most [`MAX_TASK_CHECKS`]. Never a command.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub checks: Vec<String>,
    /// How long one member should take, in minutes, 1–[`MAX_ESTIMATE_MINUTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub estimate_minutes: Option<u32>,
    /// Tasks (ids; `#2` for the second task of the same call, stored as its id) whose areas
    /// overlap this one's but whose changes never meet, at most [`MAX_NO_CONFLICT`]: the two may
    /// run at once. Either side naming the other is enough.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub no_conflict_with: Vec<String>,
    /// The milestone it belongs to (里程碑), at most [`MAX_MILESTONE_CHARS`]: the plan card
    /// groups a goal's tasks by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub milestone: Option<String>,
}

/// The step of the fallback chain that placed a task (`docs/team-dispatch.md`〈遞補〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamFallbackStep {
    /// 監工 or the person named the role (or the member) and it could take it.
    Named,
    /// A role covering its kind.
    Role,
    /// A role covering a related kind.
    RelatedRole,
    /// A member of another role, with room there, lent for it.
    Borrowed,
    /// Nobody could take it; small and low risk, 監工 does it itself (never stored on a task).
    Lead,
    /// Nobody could take it; it waits for the person to act on a suggestion.
    NeedsOwner,
    /// The person placed or pinned it (`teams.placeTask`).
    Owner,
}

/// One reason a member was chosen, most telling first; the app words each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TeamPlacementFactor {
    /// Strong at the task's kind (擅長).
    Strength { kind: WorkKind },
    /// Its results on this kind (phase 3): accepted at first review, of how many.
    Record {
        kind: WorkKind,
        #[serde(rename = "firstPassPercent")]
        first_pass_percent: u8,
        tasks: u32,
    },
    /// Usage left, as read (accounts) or estimated from recent limits (agents).
    Headroom {
        percent: u8,
        #[serde(rename = "isEstimate")]
        is_estimate: bool,
    },
    /// Its cost suits the task's size under the team's preference.
    Cost {
        tier: CostTier,
        preference: CostPreference,
    },
    /// It did a task this one builds on or shares areas with.
    Continuity { job: String },
    /// First in the person's order among those who could take it.
    OwnerOrder,
    /// The only member who could take it.
    OnlyChoice,
    /// The task asked for its engine.
    Engine { engine: WorkerEngine },
    /// It can build and test for the task's platform (phase 3); for `linux_and_mac`, `mac` when
    /// it can do both.
    Platform { platform: WorkPlatform },
    /// Few of its tasks in this role run now.
    LightLoad,
}

/// Where a task went and why (派工理由): set when it is routed, completed by the scheduler
/// with the member when it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamPlacement {
    pub step: TeamFallbackStep,
    /// The role it went to; with `needs_owner`, the role it waits in (the one its suggestion
    /// would fill, which may have no members or not exist yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    /// The role it was routed away from: named but without members, or emptied while it
    /// waited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from_role: Option<String>,
    /// The kind it was routed by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<WorkKind>,
    /// The member: the one lent (`borrowed`), pinned or named, else the one the scheduler
    /// started it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    /// At most [`MAX_PLACEMENT_FACTORS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamPlacementFactor>>"))]
    pub factors: Vec<TeamPlacementFactor>,
    /// The person pinned it to `worker`: only that member runs it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_pinned: bool,
    /// With `needs_owner`: the suggestion it waits on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub suggestion: Option<String>,
    pub at: Timestamp,
}

/// Parameters of `teams.placeTask`: the person moves a waiting task to a role or member, or
/// pins it. `pin` needs `worker`. Without `role` and `worker`, `pin: false` unpins it and lets
/// Claude Manager route it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaceTeamTask {
    pub job: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<crate::TeamMemberRef>,
    #[serde(default)]
    pub pin: bool,
}

#[cfg(test)]
#[path = "teams_dispatch_tests.rs"]
mod tests;
