//! A team's goals (目標) and its activity feed (即時動態). Each goal is one 監工 main
//! conversation: the daemon runs it on a member of the team's 監工 role and moves it to the
//! next one when that member cannot go on. See `docs/role-teams.md`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::chat::ChatRef;
use crate::team_quota::{TeamHandoverCause, TeamQuotaWindow};
use crate::teams::TeamMemberName;

/// Longest goal title, in characters.
pub const MAX_GOAL_TITLE_CHARS: usize = 120;
/// Longest first message of a goal, in bytes.
pub const MAX_GOAL_TEXT_BYTES: usize = 64 * 1024;
/// Most lead changes a goal keeps.
pub const MAX_LEAD_CHANGES: usize = 20;
/// Most activity entries one `teams.activity` answer holds.
pub const MAX_ACTIVITY_PAGE: u32 = 200;
/// Longest member-written line in an activity entry, in characters.
pub const MAX_ACTIVITY_TEXT_CHARS: usize = 300;

/// One goal: a main conversation with 監工 (`teams.goal` event).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamGoal {
    /// See [`crate::is_goal_id`].
    pub id: String,
    pub team: String,
    /// From the first message until the conversation has a title; the person may rename it.
    pub title: String,
    /// The Claude Code conversation, once it started; the same on every 監工 member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    /// The project folder it works in, one of the team's when it started (a path on this
    /// computer); absent from a daemon older than this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<String>,
    /// The 監工 member that runs it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lead: Option<TeamMemberName>,
    /// Where to watch it now (`chat.watch`) and talk to it (`chat.command`): the conversation
    /// on the lead's account. Changes when the lead changes; `None` while nobody runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat: Option<ChatRef>,
    /// The chat host that runs it now, with `chat`: the app watches the lead's terminal there
    /// (`chatHost.attach`, role `terminal`). No account's `chatHost.list` shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub host: Option<String>,
    /// Since when a menu of Claude Code's own that the chat cannot show (such as `/mcp`'s) has
    /// held the lead's terminal, once it has for a while: no message, the person's or the
    /// tasks' news, goes in until it closes. Absent while none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub menu_since: Option<Timestamp>,
    pub state: TeamGoalState,
    /// With `waiting_lead`: whom it waits for, and until when if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub waiting: Option<TeamGoalWaiting>,
    /// The latest lead changes, oldest first, at most [`MAX_LEAD_CHANGES`]: the chat shows a
    /// line for each (「改由 Personal 擔任監工」).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamLeadChange>>"))]
    pub lead_changes: Vec<TeamLeadChange>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_archived: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamGoalState {
    /// A lead's Claude Code is starting, or taking the conversation over.
    Starting,
    /// Claude Code runs it; `chat` is where.
    Running,
    /// Nothing runs it; it starts again on the current lead when someone opens it or a task
    /// of it has news.
    Idle,
    /// No 監工 member can run it now (`waiting` says why).
    WaitingLead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamGoalWaiting {
    /// The member that comes back first, when one will.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
    /// Why, in plain English for logs; the app words it from the members' states, and from
    /// `cause` when the members' states do not say.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<TeamGoalWaitCause>,
}

/// Why a goal waits for a lead, when it is not its members' own states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamGoalWaitCause {
    /// The server turned the daemon's chat engine off for now (`enginePaused`): no main
    /// conversation runs until it allows it again.
    EnginePaused,
    /// The goal's folder could not be shared with `worker` (the folder is gone, or the
    /// computer refuses access to it); `reason` says why.
    FolderNotShared,
    /// `worker`'s Claude Code did not get ready: it waited in a prompt Claude Manager could not
    /// answer (such as the folder trust question), or its plugin did not start in time. It
    /// starts again once the goal is opened (`teams.openGoal`); `reason` says which.
    ClaudeNotReady,
}

/// The main conversation moved from one 監工 member to the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamLeadChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from: Option<TeamMemberName>,
    pub to: TeamMemberName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<TeamHandoverCause>,
    /// The new lead could not take up the conversation and started a new one from a brief.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub context_lost: bool,
    pub at: Timestamp,
}

/// Parameters of `teams.startGoal`: a new main conversation, with its first message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartTeamGoal {
    pub team: String,
    pub text: String,
    /// One of the team's folders; the first when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<String>,
}

/// Names one goal, for `teams.openGoal`: make sure a lead runs it (start it again on the
/// current lead when it is idle) and answer where to watch it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamGoalTarget {
    pub goal: String,
}

/// Parameters of `teams.updateGoal`: what is given replaces what the goal had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateTeamGoal {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    /// Archiving ends its conversation (after the turn under way); its tasks go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_archived: Option<bool>,
}

/// One line of a team's activity feed, newest last in a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamActivity {
    /// From 1 for each team, never reused.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub seq: u64,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub job: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// Who it is about: the member that did it, or took over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub worker: Option<TeamMemberName>,
    pub what: TeamActivityWhat,
}

/// What happened. Member-written text is cut to [`MAX_ACTIVITY_TEXT_CHARS`]; everything else
/// the app words itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamActivityWhat {
    /// 監工 handed out tasks.
    Dispatched {
        count: u32,
    },
    /// A member started (or went on with) a task.
    Started,
    /// A member's `checkpoint`: what it just finished, and the task's progress.
    Checkpoint {
        summary: String,
        done: u32,
        total: u32,
    },
    /// A member asked the person (`to_user`) or 監工 a question.
    Asked {
        question: String,
        #[serde(rename = "toUser")]
        to_user: bool,
    },
    /// A member sent 監工 a message.
    Messaged {
        text: String,
    },
    /// A member reported; the task waits for review.
    Reported {
        summary: String,
    },
    Accepted,
    SentBack,
    Failed,
    Cancelled,
    /// The task went from `from` to `worker`.
    HandedOver {
        from: TeamMemberName,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        cause: Option<TeamHandoverCause>,
        /// The conversation went along (account to account).
        #[serde(rename = "contextKept")]
        context_kept: bool,
    },
    /// The task waits on its member for a usage window to reset (「18:40 恢復後續做」).
    LimitWait {
        window: TeamQuotaWindow,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        until: Option<Timestamp>,
    },
    /// Nobody in the role can take the task now; it is queued.
    Queued {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        until: Option<Timestamp>,
    },
    /// The goal's main conversation moved to `worker`.
    LeadChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        from: Option<TeamMemberName>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        cause: Option<TeamHandoverCause>,
    },
    /// A member needs the person: signed out, account turned off, agent missing.
    MemberNeedsYou {
        state: crate::TeamWorkerState,
    },
    /// No member could take a task: a suggestion card for the person (`teams.suggestions`).
    Suggested {
        suggestion: String,
        action: crate::TeamSuggestionAction,
    },
    /// A waiting task left a role without members for another (`docs/team-dispatch.md`).
    Rerouted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        from: Option<String>,
        step: crate::TeamFallbackStep,
    },
    /// The member the person pinned the task to left its role: the pin went with it, and the
    /// task goes to whoever the usual rules give it (`docs/team-dispatch.md`).
    Unpinned {
        worker: TeamMemberName,
    },
    /// A round of cross review ended; `worker` is the reviewer.
    CrossReviewed {
        outcome: crate::TeamCrossReviewOutcome,
        round: u32,
    },
    /// The task moved up an escalation level; `worker` is who it moved away from.
    Escalated {
        level: u8,
    },
    /// The task was merged into its goal's integration branch.
    Merged {
        branch: String,
    },
    /// Merging the task stopped; an integration task resolves it.
    MergeStopped {
        cause: crate::TeamIntegrateCause,
        files: u32,
    },
    /// The goal's final checks ended on its integration branch.
    FinalChecked {
        passed: bool,
    },
    /// The person merged the goal's integration branch into `into`.
    Landed {
        into: String,
    },
}

/// Parameters of `teams.activity`: the newest entries before `before` (all when left out).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamActivityQuery {
    pub team: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub before: Option<u64>,
    /// 50 by default, at most [`MAX_ACTIVITY_PAGE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// Result of `teams.activity`, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamActivityPage {
    pub team: String,
    pub entries: Vec<TeamActivity>,
    pub has_earlier: bool,
}

/// The `teams.activity` event: entries a team just added, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamActivityBatch {
    pub team: String,
    pub entries: Vec<TeamActivity>,
}
