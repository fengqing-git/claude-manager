//! Work orders: collaboration tasks queued per main account and started by the daemon's
//! scheduler when an eligible worker has room, reviewed by the main account (accepted or sent
//! back), with a history of every round. See `docs/delegation.md`〈工單〉.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team::TeamJobState;
use crate::team_live::TeamSpeaker;

/// Most tasks one `team.create` (or the `create_tasks` tool) adds.
pub const MAX_NEW_TASKS: usize = 100;
/// Most dependencies one task names.
pub const MAX_DEPENDENCIES: usize = 32;
/// Longest acceptance criteria, in bytes.
pub const MAX_CRITERIA_BYTES: usize = 16 * 1024;
/// Longest review text (feedback or acceptance note), in bytes.
pub const MAX_REVIEW_BYTES: usize = 16 * 1024;
/// Most conversations one `team.watching` names.
pub const MAX_WATCHED_CONVERSATIONS: usize = 256;

/// Which tasks start first: higher priority, then the queue order (`TeamJob::rank`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamPriority {
    /// Pauses a running task of the lowest priority when every eligible worker is full.
    Urgent,
    High,
    #[default]
    Normal,
    Low,
}

/// A kind of worker a task may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorkerKind {
    /// A Claude Manager account (Claude Code in its Linux).
    Account,
    Codex,
    ClaudeCode,
    Gemini,
    Antigravity,
    Custom,
    /// Any agent CLI from the catalog (`HostAgentKind::Cli`).
    Cli,
}

/// Who may do a task, among the accounts and agents its main account lists. A worker fits
/// when it is named in `accounts` or `agents`, or its kind is in `kinds`; all empty means
/// anyone listed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamEligibility {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<InstanceId>>"))]
    pub accounts: Vec<InstanceId>,
    /// `HostAgent::id`s.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamWorkerKind>>"))]
    pub kinds: Vec<TeamWorkerKind>,
}

impl TeamEligibility {
    pub fn is_anyone(&self) -> bool {
        self.accounts.is_empty() && self.agents.is_empty() && self.kinds.is_empty()
    }
}

/// Why a waiting task (`queued` or `changes_requested`) has not started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWaiting {
    pub reason: TeamWaitReason,
    /// With `dependencies`: the tasks it still waits for (ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub jobs: Vec<String>,
    /// With `worker_resting`: when the first worker that could take it may work again; absent
    /// when that is not known (`sign_in_ended`, `connections_full`, `memory_low`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// With `worker_resting`: why that worker rests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub rest: Option<TeamRestReason>,
    /// With `rest: quota`: the usage window it waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub window: Option<crate::team_quota::TeamQuotaWindow>,
    /// With `worker_resting` in a team: the member it waits for (「等 Work 恢復」).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<crate::teams::TeamMemberName>,
}

/// Why a worker takes no new tasks for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamRestReason {
    /// Its usage limit was reached, or it is close to one; `until` is when that window
    /// resets, as far as known.
    Quota,
    /// Its last runs failed right after they started (signed out, cannot start).
    StartFailures,
    /// An account whose Claude Code sign-in ended: it takes nothing, a task handed to it by
    /// name included, until someone signs in again in its terminal.
    SignInEnded,
    /// An account whose conversations hold so many MCP connections that one more Claude Code
    /// session might not get its tools: it takes nothing until some close.
    ConnectionsFull,
    /// An account whose Linux has too little memory available for one more Claude Code
    /// session: it takes nothing until some frees up.
    MemoryLow,
    /// The person paused this member (暫停這位成員, `teams.holdWorker`): it takes nothing in
    /// any team until resumed. A role whose members are all paused waits for one, or for a new
    /// member.
    Held,
}

/// A worker (an account, or an agent on this computer) that takes no new tasks for now:
/// `team.rests` and the `team.rests` event. A task handed to it by name still starts after
/// failed starts (`start_failures`), and an agent's after its usage limit (`quota`: what its
/// last message said); never past an account's usage limit or the other reasons. A person
/// ends a `quota` or `start_failures` rest early with `team.endRest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkerRest {
    /// The account, when the worker is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    /// The agent's id, when the worker is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
    pub name: String,
    /// When it takes tasks again; absent when that is not known (`sign_in_ended`,
    /// `connections_full`, `memory_low`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    pub reason: TeamRestReason,
    /// With `quota`: the window that was reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub window: Option<crate::team_quota::TeamQuotaWindow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWaitReason {
    /// A task it depends on is not accepted yet.
    Dependencies,
    /// The main account's factory is paused.
    FactoryPaused,
    /// Every eligible worker is full.
    WorkersBusy,
    /// No account or agent the main account lists fits its eligibility.
    NoEligibleWorker,
    /// It continues with its own worker, which cannot take it now: stopped listing, removed,
    /// unavailable, or resting after runs that failed at once.
    WorkerUnavailable,
    /// The main account started as many tasks as it may this minute.
    RateLimited,
    /// Every worker that could take it rests for now (`until`, `rest`).
    WorkerResting,
    /// A task it depends on (`jobs`) will not be accepted as it stands: it was cancelled,
    /// failed, or was deleted without being accepted. It starts once that task is accepted,
    /// or the dependency is removed (`team.update` `dependsOn`).
    DependencyDropped,
    /// Only agents on this computer could take it, and this Mac has almost used up the files it
    /// can have open at once: agents start nothing new until it falls back, then it starts by
    /// itself.
    OpenFilesLimit,
    /// Its role has no members: at `until` it is routed again (`docs/team-dispatch.md`).
    RoleEmpty,
    /// No member could take it: it waits for the person to act on its suggestion
    /// (`TeamPlacement::suggestion`).
    NeedsOwner,
    /// The team runs as many tasks as its dispatch policy allows (`maxRunning`).
    TeamFull,
    /// A task that changes an overlapping area of the same repository holds it (`jobs`): it
    /// starts once they are merged, cancelled or failed (`docs/team-dispatch.md`〈範圍鎖〉).
    AreaLocked,
    /// The team's task runs used today's hours (`dailyRunHours`): no run of its tasks starts
    /// before `until`, this computer's next local midnight, unless the person raises the limit.
    BudgetReached,
}

/// One task for `team.create` and the `create_tasks` tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamNewTask {
    pub title: String,
    /// What to do: goal, files, constraints. At most 32 KiB.
    pub task: String,
    /// The role it goes to (id or name), in a team; may be left out when `work` names a kind
    /// (`docs/team-dispatch.md`), refused for old tasks.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    /// How the main account will judge it done; at most [`MAX_CRITERIA_BYTES`].
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub criteria: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub priority: Option<TeamPriority>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub eligibility: Option<TeamEligibility>,
    /// `high` wakes the main account as soon as it waits for review.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub risk: Option<crate::TeamRisk>,
    /// Tasks that must be accepted first: ids, `T-0012`, or `#2` for the second task of the
    /// same call.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub depends_on: Vec<String>,
    /// The commit, branch or tag to start from, read when the task starts; `HEAD` of the folder
    /// by default.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub base: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub model: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub effort: Option<String>,
    /// Accepted and ignored: tasks have no time limit. A run that shows no output for too long
    /// is stopped and asked to check where things stand (`docs/delegation.md`).
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub timeout_minutes: Option<u32>,
    /// What the work is, for routing it in a team (`docs/team-dispatch.md`); with a `kind`
    /// the task may leave `role` out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub work: Option<crate::TeamWork>,
}

/// Parameters of `team.create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateTeamTasks {
    /// The main account, by UUID, slot, `claudeN` or name.
    pub instance: String,
    /// The repository folder the tasks work in, a path on this computer inside a folder shared
    /// with the main account.
    pub folder: String,
    /// At most [`MAX_NEW_TASKS`].
    pub tasks: Vec<TeamNewTask>,
}

/// Parameters of `team.update`: only the fields given change. The task text and criteria
/// change only before it first starts; eligibility and folder also while it has no worktree
/// (waiting, failed or paused before one was made); dependencies while it waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateTeamTask {
    pub job: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    /// An empty text removes them.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub criteria: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub priority: Option<TeamPriority>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub eligibility: Option<TeamEligibility>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub depends_on: Option<Vec<String>>,
    /// `high` wakes the main account as soon as it waits for review; any time before it
    /// finished.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub risk: Option<crate::TeamRisk>,
    /// Another repository folder (a path on this computer in a folder shared with the main
    /// account), for a task that has no worktree yet: waiting, or failed or paused before
    /// one was made (`invalid_folder`, `folder_not_shared`). It then starts afresh there with
    /// any eligible worker, on `team.retry` when it failed or paused.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<String>,
    /// Another role of its team, while it waits; it then goes to that role's members.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    /// A team task's whole description of its work, replacing the one it had, while it waits
    /// (`docs/team-dispatch.md`); a new kind or engine routes it again if it never started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub work: Option<crate::TeamWork>,
}

/// Parameters of `team.move`: puts a waiting task before another waiting task of the same
/// main account, or last; taking a priority moves it into that priority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveTeamTask {
    pub job: String,
    /// The priority it moves into; its own when left out (or `before`'s, when given).
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub priority: Option<TeamPriority>,
    /// The task it goes just before; last of its priority when left out.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub before: Option<String>,
}

/// Parameters of `team.accept`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AcceptTeamTask {
    pub job: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
}

/// Parameters of `team.sendBack`: the task goes back to the same worker and conversation with
/// this feedback, ahead of new tasks of its priority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendBackTeamTask {
    pub job: String,
    pub feedback: String,
}

/// Parameters of `team.reassign`: lets a waiting task that cannot go on with its worker (gone,
/// or its conversation lost) go to another one. The worker's conversation does not come along.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReassignTeamTask {
    pub job: String,
    /// Who may take it now; its eligibility stays when left out.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub eligibility: Option<TeamEligibility>,
    /// In a team: the member of its role to take it now (換人), keeping the worktree, branch
    /// and, account to account, the conversation.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub to: Option<crate::teams::TeamMemberRef>,
}

/// Parameters of `team.endRest`: the account or the agent on this computer, never both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndTeamRest {
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
}

/// Parameters of `team.setFactory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamFactory {
    /// The main account, by UUID, slot, `claudeN` or name.
    pub instance: String,
    /// 開工: waiting tasks start and finished ones are reviewed in the background. 暫停: neither;
    /// running tasks go on.
    pub running: bool,
}

/// Parameters of `team.watching`: the main accounts' conversations one app window shows now
/// (chat or terminal). The daemon leaves them to the app and never resumes them in the
/// background. Each window says so again at least every minute; what it said lapses after two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamWatching {
    /// The window, any stable id of at most 64 letters, digits, `-` or `_`.
    pub viewer: String,
    /// Claude Code session ids; at most [`MAX_WATCHED_CONVERSATIONS`].
    pub conversations: Vec<String>,
}

/// Result of `team.history`: everything that happened to a task, oldest first. Kept until the
/// task is deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobHistory {
    pub job: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub number: u32,
    /// The task as handed out (its latest text before it first started).
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub criteria: Option<String>,
    pub entries: Vec<TeamHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TeamHistoryEntry {
    Created(TeamCreated),
    /// One run of a worker on the task.
    Attempt(Box<TeamAttempt>),
    Review(TeamReview),
    /// The task left its worker, and that worker's conversation.
    Reassigned(TeamReassigned),
    /// The worker asked; the task waited for the answer. A field of its own: the question
    /// has a `kind` too.
    Question {
        question: crate::team_questions::TeamQuestion,
    },
    Answer(crate::team_questions::TeamAnswer),
    /// The project's check command after a run (`team_checks`).
    Check(crate::TeamCheck),
    /// It was asked to run again (`team.retry`, or by itself after a run failed for a
    /// reason that tends to pass); the run itself follows as an `attempt`.
    Retry(TeamRetry),
    /// It was cancelled.
    Cancelled(TeamCancelled),
    /// A round of cross review by a member of another engine ended.
    CrossReview(crate::TeamCrossReview),
    /// It moved up an escalation level.
    Escalated(crate::TeamEscalated),
    /// Merging it into its goal's integration branch.
    Merge(crate::TeamMergeRecord),
}

/// A retry asked for: by the person (`by: user`), or by Claude Manager itself (no `by`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamRetry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<TeamSpeaker>,
    pub at: Timestamp,
}

/// Who cancelled a task, and when; a running one stops as its run ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCancelled {
    pub by: TeamSpeaker,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCreated {
    pub by: TeamSpeaker,
    /// With `leader` in a team: the 監工 account that handed it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead: Option<crate::teams::TeamMemberName>,
    pub priority: TeamPriority,
    pub at: Timestamp,
}

/// Who worked on a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamWorker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
    pub name: String,
}

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamAttemptCause {
    /// The task itself, the first time.
    Task,
    /// Going on after a pause, an urgent task or a restart.
    Continue,
    /// A follow-up or message from the main account or the user.
    Reply,
    /// Changes the main account asked for (`answers` says which review).
    Fix,
    /// Tried again: by the person after it failed or paused (`team.retry`, `by: user`), or by
    /// itself (`by: daemon`) after a run failed as it started for a reason that tends to pass,
    /// or its worker went away under it.
    Retry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAttempt {
    pub worker: TeamWorker,
    pub cause: TeamAttemptCause,
    /// With `fix`: the review round it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub answers: Option<u32>,
    /// With `retry`: `user` when the person tried it again (`team.retry`); absent when Claude
    /// Manager tried again by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub by: Option<TeamSpeaker>,
    /// The worker's conversation (Claude Code session, Codex thread…), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    pub branch: String,
    /// The commit the branch started from.
    pub base: String,
    /// The branch's commit when the run ended, when it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub head: Option<String>,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
    /// The state the run left the task in.
    pub outcome: TeamJobState,
    /// Why it failed or paused, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// What `note` is about, as `TeamJob::note_kind` says it (`interrupted` for a run a crash
    /// or a lost worker ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note_kind: Option<crate::TeamNoteKind>,
    /// The worker's report, at most 30,000 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub changed_files: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub diff_stat: Option<String>,
    /// `<short sha> <subject>`, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub commits: Vec<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub worked_seconds: u64,
    /// Input and output tokens the worker reported, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tokens: Option<TeamTokens>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamTokens {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub input: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub output: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamVerdict {
    Accepted,
    SentBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReview {
    /// 1 for the first review of the task, and so on.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub round: u32,
    /// The main account's Claude (`leader`) or the user in the app.
    pub by: TeamSpeaker,
    pub verdict: TeamVerdict,
    /// The feedback, or the acceptance note; may be empty when accepted.
    pub text: String,
    /// The branch's commit that was reviewed, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReassigned {
    pub by: TeamSpeaker,
    pub from: TeamWorker,
    /// The worker's conversation stayed behind: the next one starts without it (it still
    /// works in the same worktree and branch, with the task's files as they were).
    pub context_lost: bool,
    /// Why, when Claude Manager handed it over by itself (`by` is then `leader`: the main
    /// account's scheduler).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<crate::team_quota::TeamHandoverCause>,
    /// The worker that took it over, once it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub to: Option<TeamWorker>,
    pub at: Timestamp,
}

/// A background acceptance run: the main account's conversation resumed without a window
/// (`claude -p --resume`) to review what its tasks handed back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAcceptance {
    pub leader: InstanceId,
    pub conversation: String,
    pub state: TeamAcceptanceState,
    /// The tasks whose notifications it carries.
    pub jobs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
    /// Why it holds or failed, for clients to word; `None` while it runs or after it worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<TeamAcceptanceReason>,
    /// Why it failed or holds, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
    /// How long the run took, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub worked_seconds: Option<u64>,
    /// Input and output tokens the run reported, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub tokens: Option<TeamTokens>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamAcceptanceState {
    Running,
    Done,
    Failed,
    /// It does not run for now (`reason` says why); the notifications wait for the app, or for
    /// what holds it to clear. A `team.acceptance` event follows when it changes.
    Held,
    /// What held it cleared: told once in a `team.acceptance` event, so that clients drop the
    /// hold without asking again; `team.acceptances` does not list it.
    Cleared,
}

/// Why a background acceptance holds or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamAcceptanceReason {
    /// The main account's Linux is not running.
    MainAccountStopped,
    /// Too many background turns in the conversation in the last hour.
    LoopGuard,
    FactoryPaused,
    /// A window shows the conversation: the app delivers instead.
    ConversationOpen,
    /// The last run failed; it tries again later.
    FailedRetry,
    /// The conversation is in Claude Desktop (桌面版), which is open: its news goes with its
    /// next team call, and it is reviewed in the background once Claude Desktop closes.
    ConversationInDesktop,
}

#[cfg(test)]
#[path = "team_orders_tests.rs"]
mod tests;
