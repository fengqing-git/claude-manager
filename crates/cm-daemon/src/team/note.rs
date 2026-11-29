//! What a task's `note` says: kept as a kind with its details, and written out in the
//! language the user chose for the app; the main account's Claude Code always reads English.
//! Each says what happened and what to do. Details that come from git or the helper stay as
//! they were.

mod japanese;
mod simplified;
mod traditional;

use cm_model::Language;
use cm_proto::{TeamNoteKind, TeamQuotaWindow};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Note {
    /// A new task: where it starts.
    Starting {
        base: String,
    },
    /// A new task waits for its turn to make its worktree: another task's is being made in the
    /// same repository, or, with `is_capacity`, as many as may be made at once in all of them.
    WorktreeQueued {
        base: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_capacity: bool,
        /// Worktrees to be made before its own.
        #[serde(default)]
        ahead: u32,
    },
    BranchTaken {
        taken: String,
        used: String,
    },
    /// A clean-up did not finish while the worktree's files were set aside in `folder`: with
    /// `is_kept`, some could not go back (their names were taken) and wait for the person;
    /// else Claude Manager puts them back before the task works there again.
    FilesSetAside {
        folder: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_kept: bool,
    },
    InvalidFolder,
    HelperDidNotStart {
        helper: String,
        problem: String,
    },
    /// Preparing the branch failed; `problem` is what git or Claude Manager said.
    BranchFailed {
        problem: String,
    },
    /// The helper does not see the repository; with `problem`, sharing it by itself as the
    /// task started did not work, for that reason.
    FolderNotShared {
        helper: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    FolderReadOnly {
        helper: String,
    },
    /// No account of the task's team can change `folder`, where `agent` works: git in one of
    /// their Linux makes and reads its worktree. It waits, and starts by itself once one can.
    NoTeamAccount {
        agent: String,
        folder: String,
    },
    ClaudeDidNotStart {
        helper: String,
        problem: String,
    },
    /// Claude Code in `helper` started without the `servers` it needs (their MCP servers did
    /// not connect), so its run was ended before it worked; it is tried again.
    ToolsMissing {
        helper: String,
        servers: Vec<String>,
    },
    BranchUnread {
        problem: String,
    },
    PausedBeforeStart,
    /// From before tasks had no time limit: kept so that notes stored then still read.
    TimedOut {
        minutes: u64,
    },
    /// Claude Manager stopped while the task ran; it can be resumed.
    StoppedWhileRunning,
    StoppedBeforeStart,
    NoConversation,
    Paused {
        /// The step that was cut short.
        step: Option<String>,
        /// Background jobs on this computer that stopped with it.
        host_jobs: Vec<String>,
    },
    SignedOut {
        helper: String,
    },
    UsageLimit {
        helper: String,
        /// When the limit resets, as the message said.
        #[serde(default)]
        reset: Option<String>,
        /// The window the message named, when it named one.
        #[serde(default)]
        window: Option<TeamQuotaWindow>,
    },
    ReportedError {
        line: String,
    },
    HelperStopped {
        helper: String,
    },
    NoReport {
        code: String,
        /// The first line it wrote, when it said anything.
        #[serde(default)]
        reason: Option<String>,
    },
    /// An agent on this computer could not start; `problem` says why.
    AgentDidNotStart {
        agent: String,
        problem: String,
    },
    AgentSignedOut {
        agent: String,
    },
    AgentUsageLimit {
        agent: String,
        #[serde(default)]
        reset: Option<String>,
    },
    /// The agent refused the task's model; it is no longer offered and a reply runs with the
    /// agent's default. `reason` is what the agent said.
    /// Later runs ask for `instead` when the agent's sign-in offers a model; without one, a
    /// reply runs with the agent's own default, unless that is the model it refused
    /// (`was_default`), which its sign-in cannot use.
    AgentModelRefused {
        agent: String,
        model: String,
        reason: String,
        #[serde(default)]
        instead: Option<String>,
        #[serde(default)]
        was_default: bool,
    },
    AgentReportedError {
        agent: String,
        line: String,
    },
    AgentNoReport {
        agent: String,
        code: String,
        #[serde(default)]
        reason: Option<String>,
    },
    AgentNoConversation {
        agent: String,
    },
    /// Git found the worktree's `.git` file unreadable: the git guard moved it aside.
    GitGuardMoved,
    /// Paused for an urgent task, named by its title (`to`; notes from before name it by its
    /// number, such as `T-0012`); it goes on by itself.
    Yielded {
        to: String,
    },
    /// Claude Manager stopped while it ran; it goes on by itself when its worker has room.
    Requeued,
    /// A task of a team leaves its member (`from`) for `cause` and goes to the next member of
    /// its role, in the same worktree and branch.
    HandingOver {
        from: String,
        cause: cm_proto::TeamHandoverCause,
    },
    /// The run failed within its first minute for a reason that tends to pass (`reason`, as
    /// the run's note said it); tried again by itself. `attempt` is the next try's number.
    Retrying {
        attempt: u32,
        of: u32,
        reason: String,
    },
    /// The worker's run ended under it (its program died, its Linux stopped); it goes on by
    /// itself, in the same conversation when there is one.
    Interrupted {
        reason: String,
    },
    /// Tried `attempts` times, each failing: the person decides.
    GaveUp {
        attempts: u32,
        reason: String,
    },
    /// Nothing came from `helper` for `minutes`, the quiet it was allowed, during `step` or
    /// between steps; its run was stopped, and the next one asks it to check and go on.
    Unresponsive {
        helper: String,
        minutes: u64,
        #[serde(default)]
        step: Option<String>,
    },
    /// `helper` went quiet again after it was asked `checks` times to check and go on (the
    /// last time for `minutes`): the tries are used up and the person decides.
    NoProgress {
        helper: String,
        checks: u32,
        minutes: u64,
    },
    /// The helper reported, then its program ended with an error (`reason`).
    ErrorAfterReport {
        reason: String,
    },
    /// `worker` is out of its usage quota until `until`; the task waits for a worker. On a
    /// 5-hour limit it waits for that worker; on a weekly one it goes to someone else.
    LimitWait {
        worker: String,
        until: jiff::Timestamp,
        #[serde(default)]
        window: Option<TeamQuotaWindow>,
    },
    /// `helper` could not resume the task's conversation (one it cannot see, after a
    /// handover): it goes on in the same worktree and branch with a handover brief.
    ConversationMissing {
        helper: String,
    },
    /// The helper's Linux has no disk space left.
    DiskFull {
        helper: String,
    },
    /// This computer has no disk space left, for an agent on it.
    AgentDiskFull {
        agent: String,
    },
    /// The helper's organization allows Claude Code only up to `max` (when its message said
    /// which), and the one in its Linux is newer: Claude Code would not start.
    ClaudeVersionNotAllowed {
        helper: String,
        max: Option<String>,
    },
    /// Sent back too often (`docs/team-dispatch.md`〈逐級升級〉, level 3): it failed, and 監工
    /// splits it differently or rewrites it.
    Escalated {
        /// Rejections counted at the last level.
        rejections: u32,
        /// The members that worked on it; 0 in notes from before it was counted.
        #[serde(default, skip_serializing_if = "is_zero")]
        members: u32,
    },
    /// Merging it into its goal's integration branch stopped (part A2): on a conflict in
    /// `files`, or on the merge check `check` failing. An integration task resolves it, when
    /// one could be handed out (`integration`, its title).
    MergeConflict {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration: Option<String>,
    },
}

/// A time a note shows, on this computer's clock.
fn local(at: jiff::Timestamp) -> String {
    at.to_zoned(jiff::tz::TimeZone::system())
        .strftime("%m-%d %H:%M")
        .to_string()
}

impl Note {
    /// What it is about, for clients that offer the fix.
    pub(super) fn kind(&self) -> TeamNoteKind {
        match self {
            Self::Starting { .. } => TeamNoteKind::Starting,
            Self::WorktreeQueued { .. } => TeamNoteKind::WorktreeQueued,
            Self::FilesSetAside { .. } => TeamNoteKind::FilesSetAside,
            Self::BranchTaken { .. } => TeamNoteKind::BranchTaken,
            Self::InvalidFolder => TeamNoteKind::InvalidFolder,
            Self::HelperDidNotStart { .. } => TeamNoteKind::HelperDidNotStart,
            Self::BranchFailed { .. } => TeamNoteKind::BranchFailed,
            Self::FolderNotShared { .. } => TeamNoteKind::FolderNotShared,
            Self::FolderReadOnly { .. } => TeamNoteKind::FolderReadOnly,
            Self::NoTeamAccount { .. } => TeamNoteKind::FolderNotShared,
            Self::ClaudeDidNotStart { .. } | Self::ToolsMissing { .. } => {
                TeamNoteKind::ClaudeDidNotStart
            }
            Self::BranchUnread { .. } => TeamNoteKind::BranchUnread,
            Self::PausedBeforeStart => TeamNoteKind::PausedBeforeStart,
            Self::TimedOut { .. } => TeamNoteKind::TimedOut,
            Self::StoppedWhileRunning => TeamNoteKind::StoppedWhileRunning,
            Self::StoppedBeforeStart => TeamNoteKind::StoppedBeforeStart,
            Self::NoConversation => TeamNoteKind::NoConversation,
            Self::Paused { .. } => TeamNoteKind::Paused,
            Self::SignedOut { .. } => TeamNoteKind::SignedOut,
            Self::UsageLimit { .. } => TeamNoteKind::UsageLimit,
            Self::ReportedError { .. } => TeamNoteKind::ReportedError,
            Self::HelperStopped { .. } => TeamNoteKind::HelperStopped,
            Self::NoReport { .. } => TeamNoteKind::NoReport,
            Self::AgentDidNotStart { .. } => TeamNoteKind::AgentDidNotStart,
            Self::AgentSignedOut { .. } => TeamNoteKind::AgentSignedOut,
            Self::AgentUsageLimit { .. } => TeamNoteKind::AgentUsageLimit,
            Self::AgentModelRefused { .. } => TeamNoteKind::AgentModelRefused,
            Self::AgentReportedError { .. } => TeamNoteKind::AgentReportedError,
            Self::AgentNoReport { .. } => TeamNoteKind::AgentNoReport,
            Self::AgentNoConversation { .. } => TeamNoteKind::AgentNoConversation,
            Self::GitGuardMoved => TeamNoteKind::GitGuardMoved,
            Self::Yielded { .. } => TeamNoteKind::Yielded,
            Self::Requeued | Self::HandingOver { .. } => TeamNoteKind::Requeued,
            Self::Retrying { .. } => TeamNoteKind::Retrying,
            Self::Interrupted { .. } => TeamNoteKind::Interrupted,
            Self::GaveUp { .. } => TeamNoteKind::GaveUp,
            Self::Unresponsive { .. } => TeamNoteKind::Unresponsive,
            // Out of tries, as a failure: what clients offer for one that gave up.
            Self::NoProgress { .. } => TeamNoteKind::GaveUp,
            Self::ErrorAfterReport { .. } => TeamNoteKind::ErrorAfterReport,
            Self::LimitWait { .. } => TeamNoteKind::LimitWait,
            Self::ConversationMissing { .. } => TeamNoteKind::Interrupted,
            Self::DiskFull { .. } => TeamNoteKind::DiskFull,
            Self::AgentDiskFull { .. } => TeamNoteKind::AgentDiskFull,
            // Claude Code would not start; once fixed in the terminal the task is tried again.
            Self::ClaudeVersionNotAllowed { .. } => TeamNoteKind::ClaudeDidNotStart,
            Self::Escalated { .. } => TeamNoteKind::Escalated,
            Self::MergeConflict { .. } => TeamNoteKind::MergeConflict,
        }
    }

    /// Where a task waiting to make its worktree is in line.
    pub(super) fn worktree_queue(&self) -> Option<cm_proto::TeamWorktreeQueue> {
        let Self::WorktreeQueued {
            is_capacity, ahead, ..
        } = self
        else {
            return None;
        };
        Some(cm_proto::TeamWorktreeQueue {
            reason: if *is_capacity {
                cm_proto::TeamWorktreeWait::Capacity
            } else {
                cm_proto::TeamWorktreeWait::Repository
            },
            ahead: *ahead,
        })
    }

    pub(super) fn text(&self, language: Language) -> String {
        match language {
            Language::En => self.english(),
            Language::ZhTw => self.chinese(),
            Language::ZhCn => self.simplified_chinese(),
            Language::Ja => self.japanese(),
        }
    }

    fn english(&self) -> String {
        match self {
            Self::Starting { base } => {
                format!("Starts from {base}; changes not committed are not included.")
            }
            Self::WorktreeQueued {
                base,
                is_capacity: false,
                ahead,
            } => format!(
                "Waits while another task's worktree in this repository is made, one at a time \
                 so that they do not slow each other down; {}. Then it starts from {base}.",
                english_line(*ahead)
            ),
            Self::WorktreeQueued {
                base,
                is_capacity: true,
                ahead,
            } => format!(
                "Waits for its turn to make its worktree: Claude Manager makes at most {} at \
                 once, in all repositories, so that they do not slow each other down; {}. Then \
                 it starts from {base}.",
                super::worktrees::MAX_MAKING,
                english_line(*ahead)
            ),
            Self::BranchTaken { taken, used } => format!(
                "{taken} already existed, so the task uses {used}. Nothing to do; review {used}."
            ),
            Self::FilesSetAside {
                folder,
                is_kept: true,
            } => format!(
                "Cleaning up did not finish, and some of the worktree's files could not go back \
                 because their names were taken: they are in {folder}. Move them back (or delete \
                 them) before the task goes on."
            ),
            Self::FilesSetAside {
                folder,
                is_kept: false,
            } => format!(
                "Cleaning up did not finish; the worktree's files are set aside in {folder}, and \
                 Claude Manager puts them back before the task works there again."
            ),
            Self::InvalidFolder => "The task's folder is not valid.".into(),
            Self::HelperDidNotStart { helper, problem } => format!(
                "{helper}'s sandbox could not start: {problem}. Start {helper} once in Claude \
                 Manager to see why, then resume the task."
            ),
            Self::BranchFailed { problem } => problem.clone(),
            Self::FolderNotShared {
                helper,
                problem: None,
            } => format!(
                "The repository is not shared with {helper}. Share the folder with {helper} \
                 in Claude Manager, then try the task again; it continues without being \
                 handed over again."
            ),
            Self::FolderNotShared {
                helper,
                problem: Some(problem),
            } => format!(
                "Claude Manager could not share the repository with {helper} before it started: \
                 {problem}. Then try the task again; it continues without being handed over \
                 again."
            ),
            Self::NoTeamAccount { agent, folder } => format!(
                "No account of the team can change {folder}, and git in one of their sandboxes \
                 makes {agent}'s worktree. Share the folder, able to change it, with the team's \
                 lead or another of its accounts; the task then starts by itself."
            ),
            Self::FolderReadOnly { helper } => format!(
                "{helper} may only read the repository. Let {helper} change the folder in \
                 Claude Manager, then try the task again; it continues without being handed \
                 over again."
            ),
            Self::ClaudeDidNotStart { helper, problem } => format!(
                "Claude Code could not start in {helper}: {problem}. Open {helper} once to \
                 check Claude Code, then resume the task."
            ),
            Self::ToolsMissing { helper, servers } => format!(
                "Claude Code in {helper} started without its {} tools: their MCP servers did not \
                 connect. Claude Manager stopped the run before it worked.",
                servers.join(" and ")
            ),
            Self::BranchUnread { problem } => format!("The branch could not be read: {problem}"),
            Self::PausedBeforeStart => "Paused before it started working again.".into(),
            Self::TimedOut { minutes } => {
                let plural = if *minutes == 1 { "" } else { "s" };
                format!(
                    "It ran longer than its limit of {minutes} minute{plural} and was stopped. \
                     Reply to continue in the same conversation."
                )
            }
            Self::StoppedWhileRunning => {
                "Claude Manager stopped while the task ran. Resume it to continue.".into()
            }
            Self::StoppedBeforeStart => "Claude Manager stopped before the task started.".into(),
            Self::NoConversation => "Claude Code ended before it started a conversation.".into(),
            Self::Paused { step, host_jobs } => {
                let mut note = match step {
                    Some(step) => {
                        format!("Paused before \"{step}\" finished; that step may be incomplete.")
                    }
                    None => "Paused after a step finished.".to_owned(),
                };
                if !host_jobs.is_empty() {
                    note.push_str(" Background jobs it started on this computer stopped with it: ");
                    note.push_str(&host_jobs.join("; "));
                    note.push('.');
                }
                note
            }
            Self::SignedOut { helper } => format!(
                "{helper}'s Claude Code is not signed in. Open {helper} and sign in to Claude, \
                 then try the task again; it continues without being handed over again."
            ),
            Self::UsageLimit {
                helper,
                reset,
                window,
            } => {
                let limit = match window {
                    Some(TeamQuotaWindow::FiveHour) => "5-hour usage limit",
                    Some(TeamQuotaWindow::Weekly) => "weekly usage limit",
                    None => "usage limit",
                };
                match reset {
                    Some(reset) => format!(
                        "{helper} reached its Claude {limit}, which resets {reset}. Claude \
                         Manager waits for it or hands the task to another account by itself."
                    ),
                    None => format!(
                        "{helper} reached its Claude {limit}. Claude Manager waits for it or \
                         hands the task to another account by itself."
                    ),
                }
            }
            Self::ReportedError { line } => format!("Claude Code reported an error: {line}"),
            Self::HelperStopped { helper } => {
                format!("{helper}'s sandbox stopped while it worked. Resume the task to continue.")
            }
            Self::NoReport { code, reason } => match reason {
                Some(reason) => {
                    format!("Claude Code ended without a report (exit code {code}): {reason}")
                }
                None => format!("Claude Code ended without a report (exit code {code})."),
            },
            Self::AgentDidNotStart { agent, problem } => format!(
                "{agent} could not start on this computer: {problem}. Check {agent} under \
                 Collaborators in Claude Manager, then try again."
            ),
            Self::AgentSignedOut { agent } => format!(
                "{agent} is not signed in on this computer. Sign it in once in a terminal, \
                 then resume the task."
            ),
            Self::AgentUsageLimit { agent, reset } => match reset {
                Some(reset) => format!(
                    "{agent} reached its usage limit, which resets {reset}. Resume the task \
                     after that, or hand it to someone else."
                ),
                None => format!(
                    "{agent} reached its usage limit. Resume the task later, or hand it to \
                     someone else."
                ),
            },
            Self::AgentModelRefused {
                agent,
                model,
                reason,
                instead,
                was_default,
            } => {
                let reason = reason.trim_end_matches('.');
                match (instead, was_default) {
                    (Some(instead), _) => format!(
                        "{agent} cannot use the model {model}: {reason}. Claude Manager no \
                         longer offers {model} for {agent}. Reply to the task to try again with \
                         {instead}, or hand it over again with another model that helpers lists."
                    ),
                    (None, true) => format!(
                        "{agent} cannot use the model {model}, its own default: {reason}. Its \
                         sign-in cannot use this model (for example, its plan expired or does \
                         not include it). Check {agent}'s subscription and sign-in, or pick \
                         another model for {agent} under Collaborators in Claude Manager, then \
                         try the task again."
                    ),
                    (None, false) => format!(
                        "{agent} cannot use the model {model}: {reason}. Claude Manager no \
                         longer offers {model} for {agent}. Reply to the task to try again with \
                         {agent}'s default model, or hand it over again with another model that \
                         helpers lists."
                    ),
                }
            }
            Self::AgentReportedError { agent, line } => {
                format!("{agent} reported an error: {line}")
            }
            Self::AgentNoReport {
                agent,
                code,
                reason,
            } => match reason {
                Some(reason) => {
                    format!("{agent} ended without a report (exit code {code}): {reason}")
                }
                None => format!("{agent} ended without a report (exit code {code})."),
            },
            Self::AgentNoConversation { agent } => {
                format!("{agent} ended before it started a conversation.")
            }
            Self::GitGuardMoved => "Claude Manager's Git guard moved the worktree's .git file \
                aside, so git cannot use the worktree. Open Git guard in Shared Folders, put the \
                file back if you trust it, then try again."
                .into(),
            Self::Yielded { to } => format!(
                "Paused at the end of a step so that the urgent task \"{to}\" could start. It goes \
                 on in the same conversation by itself once there is room."
            ),
            Self::Requeued => "Claude Manager stopped while the task ran. It goes on in the same \
                conversation by itself once its worker has room."
                .into(),
            Self::HandingOver { from, cause } => format!(
                "{from} stopped working on the task: {}. It goes to the next member of its \
                 role, in the same worktree and branch.",
                english_cause(*cause)
            ),
            Self::Retrying {
                attempt,
                of,
                reason,
            } => format!(
                "The run failed as it started: {reason}. Claude Manager tries again by itself \
                 (attempt {attempt} of {of})."
            ),
            Self::Interrupted { reason } => format!(
                "The worker's run ended before it reported: {reason}. It goes on by itself, in \
                 the same conversation when there is one."
            ),
            Self::GaveUp { attempts, reason } => format!(
                "It failed {attempts} times in a row: {reason}. Check the worker, then try the \
                 task again or reassign it."
            ),
            Self::Unresponsive {
                helper,
                minutes,
                step,
            } => {
                let place = match step {
                    Some(step) => format!("during \"{step}\""),
                    None => "between steps".to_owned(),
                };
                format!(
                    "{helper} showed no output for {minutes} minutes {place}, so Claude Manager \
                     stopped the run and asked {helper} to check where things stand and continue."
                )
            }
            Self::NoProgress {
                helper,
                checks,
                minutes,
            } => {
                let plural = if *checks == 1 { "" } else { "s" };
                format!(
                    "{helper} showed no progress again after Claude Manager asked it {checks} \
                     time{plural} to check where things stand and continue: the last run gave no \
                     output for {minutes} minutes and was stopped. Check {helper}, then try the \
                     task again or reassign it."
                )
            }
            Self::ErrorAfterReport { reason } => format!(
                "The helper reported, then its program ended with an error: {reason}. The \
                 report stands."
            ),
            Self::LimitWait {
                worker,
                until,
                window,
            } => match window {
                Some(TeamQuotaWindow::FiveHour) => format!(
                    "{worker} reached its 5-hour usage limit; it takes no tasks until {until}. \
                     The task waits for it and goes on in the same conversation by itself.",
                    until = local(*until)
                ),
                Some(TeamQuotaWindow::Weekly) => format!(
                    "{worker} reached its weekly usage limit; it takes no tasks until {until}. \
                     The task goes to another account with room, which goes on in the same \
                     worktree and branch; while no one has room, it waits for the first to be \
                     back.",
                    until = local(*until)
                ),
                None => format!(
                    "{worker} reached its usage limit; it takes no tasks until {until}. The \
                     task waits for a worker and goes on by itself.",
                    until = local(*until)
                ),
            },
            Self::ConversationMissing { helper } => format!(
                "{helper} could not resume the task's conversation, so it goes on in the same \
                 worktree and branch with a handover brief; the work there is all kept."
            ),
            Self::DiskFull { helper } => format!(
                "{helper}'s sandbox has no disk space left (No space left on device). Free up \
                 space in {helper}'s sandbox, then try the task again."
            ),
            Self::AgentDiskFull { agent } => format!(
                "This computer has no disk space left (No space left on device), so {agent} \
                 could not work. Free up space on this computer, then try the task again."
            ),
            Self::ClaudeVersionNotAllowed {
                helper,
                max: Some(max),
            } => format!(
                "{helper}'s organization allows Claude Code only up to version {max}, and the \
                 one in {helper}'s sandbox is newer, so it would not start. In {helper}'s \
                 terminal, run `claude install {max}`, then try the task again."
            ),
            Self::ClaudeVersionNotAllowed { helper, max: None } => format!(
                "{helper}'s organization allows only an older Claude Code than the one in \
                 {helper}'s sandbox, so it would not start. In {helper}'s terminal, run \
                 `claude install <version>` with the newest version the organization allows, \
                 then try the task again."
            ),
            Self::Escalated {
                rejections,
                members: 1,
            } => format!(
                "Its only member could not get it accepted: it was sent back {rejections} more \
                 times, and nobody else in its role can do it. The lead splits it differently or \
                 rewrites it."
            ),
            Self::Escalated {
                rejections,
                members: 0,
            } => format!(
                "Its members could not get it accepted: it was sent back {rejections} more \
                 times. The lead splits it differently or rewrites it."
            ),
            Self::Escalated {
                rejections,
                members,
            } => format!(
                "{members} members could not get it accepted: it was sent back {rejections} more \
                 times after it went to the last. The lead splits it differently or rewrites it."
            ),
            Self::MergeConflict {
                files,
                check,
                integration,
            } => {
                let why = match check {
                    Some(check) => format!("the merge check {check} failed on it"),
                    None => format!("it conflicts in {}", merge_files(files)),
                };
                match integration {
                    Some(title) => format!(
                        "Merging it into the goal's integration branch stopped: {why}. \
                         \"{title}\" resolves it; the merge goes on once that is accepted."
                    ),
                    None => format!(
                        "Merging it into the goal's integration branch stopped: {why}. Nobody \
                         could be given the task that resolves it yet; the lead was told."
                    ),
                }
            }
        }
    }

    /// As stored in the database.
    pub(super) fn stored(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    pub(super) fn from_stored(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// The first files of a conflict, and how many more.
pub(super) fn merge_files(files: &[String]) -> String {
    const SHOWN: usize = 3;
    let shown: Vec<&str> = files.iter().take(SHOWN).map(String::as_str).collect();
    match files.len().saturating_sub(SHOWN) {
        0 => shown.join(", "),
        more => format!("{} (+{more})", shown.join(", ")),
    }
}

/// `it is next`, `2 worktrees are ahead of it`.
fn english_line(ahead: u32) -> String {
    match ahead {
        0 => "it is next".to_owned(),
        1 => "1 worktree is ahead of it".to_owned(),
        ahead => format!("{ahead} worktrees are ahead of it"),
    }
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;

/// Why a member left a task, as the English note says it.
fn english_cause(cause: cm_proto::TeamHandoverCause) -> &'static str {
    use cm_proto::TeamHandoverCause as Cause;
    match cause {
        Cause::WeeklyLimit => "it reached its weekly usage limit",
        Cause::FiveHourLimit => "it reached its 5-hour usage limit",
        Cause::Failures => "its runs failed again and again",
        Cause::SignInEnded => "its Claude Code sign-in ended",
        Cause::MemberHeld => "it was paused",
        Cause::MemberRemoved => "it left the role",
        Cause::Unavailable => "it cannot run now",
        Cause::Rerouted => "its role had nobody who could take it",
        Cause::Escalated => "its work was sent back twice",
    }
}
