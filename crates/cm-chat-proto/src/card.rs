use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::limits;
use crate::status::PermissionModeId;

/// Something Claude waits on the person for. The card's id is its item's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub ask: CardAsk,
    pub state: CardState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardAsk {
    /// May a tool run? `subject` is what it acts on, in one line.
    Permission {
        tool: String,
        subject: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        description: Option<String>,
        /// Ways to remember the answer, as the CLI suggested them.
        #[serde(default)]
        options: Vec<PermissionOption>,
        /// Everything the call was given, as text: what is approved, beyond its first line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        detail: Option<String>,
        /// The whole detail's length when `detail` holds only its start.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        detail_total: Option<u32>,
    },
    Question {
        questions: Vec<Question>,
    },
    PlanReview {
        plan: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        plan_total: Option<u32>,
        /// The modes the work may go on in once the plan is approved.
        #[serde(default)]
        then: Vec<PermissionModeId>,
    },
    /// Claude wants to start a conversation of its own, a sub-session of this one. What came of
    /// the card is the daemon's to say once it is answered: the `session` it started as, or why
    /// it could not start. A viewer without `subSessions` gets none of the fields past `prompt`.
    SubSession {
        title: String,
        prompt: String,
        /// The folder Claude named for it, as Linux names it; none for where this conversation
        /// works now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        folder: Option<String>,
        /// It starts in a new git worktree of that folder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_worktree: bool,
        /// The session it started in, once started.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        session: Option<String>,
        /// Why it did not start though asked, or though Start was pressed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        refusal: Option<SubSessionRefusal>,
        /// With `refusal` `chatLimit`: how many of the person's conversations are kept at most.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        limit: Option<u32>,
    },
    #[serde(other)]
    Unknown,
}

impl CardAsk {
    /// Whether a viewer other than the desktop may answer it: within the card limits of
    /// `protocol.md` (大小限制), and nothing the person approves is cut short.
    pub fn is_answerable_away(&self) -> bool {
        match self {
            CardAsk::Permission {
                options,
                detail_total,
                ..
            } => options.len() <= limits::MAX_PERMISSION_OPTIONS && detail_total.is_none(),
            CardAsk::Question { questions } => {
                (1..=limits::MAX_QUESTIONS).contains(&questions.len())
                    && questions.iter().all(|question| {
                        (limits::MIN_QUESTION_OPTIONS..=limits::MAX_QUESTION_OPTIONS)
                            .contains(&question.options.len())
                            && question.options.iter().all(|option| {
                                option.label.chars().count() <= limits::MAX_LINE_CHARS
                            })
                    })
            }
            CardAsk::PlanReview { plan_total, .. } => plan_total.is_none(),
            // Its title is a line; what it would do is the card's whole question.
            CardAsk::SubSession { .. } => true,
            CardAsk::Unknown => false,
        }
    }
}

/// One way to remember a permission answer; `index` is the CLI's suggestion it applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub index: u8,
    pub kind: OptionKind,
    pub scope: OptionScope,
    /// `Bash(npm test)` or `Bash` for a whole tool; a mode; paths.
    #[serde(default)]
    pub subjects: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OptionKind {
    Rule,
    Mode,
    Directory,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum OptionScope {
    Session,
    Local,
    Project,
    User,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub is_multi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardState {
    Pending,
    /// The first answer, from whichever viewer gave it; later ones get `alreadyAnswered`.
    Answered {
        answer: CardAnswer,
        by: ViewerKind,
        at: Timestamp,
        /// Which viewer of its kind: a viewer tells its own answer from another window's or
        /// another phone's by comparing `id` with its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        viewer: Option<ViewerRef>,
        /// How the answer read on its card, in words, when that is all the daemon knows of it:
        /// an answer it learned from the bridge's log rather than took itself, whose `answer`
        /// then holds only the decision. Show it in place of what `answer` lacks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        label: Option<String>,
    },
    /// Allowed here, and the hooks beneath the plugin decided otherwise.
    Settled {
        answer: CardAnswer,
        outcome: Overruled,
        #[serde(default)]
        reason: String,
    },
    /// Handed to the CLI's own dialog in the terminal.
    InTerminal {
        /// Nobody answered it while the plugin's hook could wait, so it moved there by itself:
        /// an answer sent after that is refused (`busy`, `expired`). Older viewers leave it out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_expired: bool,
    },
    /// Nobody will answer it now: the turn ended or was stopped.
    Cancelled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ViewerKind {
    Desktop,
    Phone,
    #[serde(other)]
    Unknown,
}

/// One viewer among a conversation's, as the others are told of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ViewerRef {
    /// The daemon's id for it: a desktop window's place, or a paired phone's id. Opaque; compare
    /// it, never show it.
    pub id: String,
    /// A phone's name as it was paired, at most [`limits::MAX_VIEWER_NAME_CHARS`], for
    /// "allowed on Zoe's iPhone". Desktop windows have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Overruled {
    Denied,
    /// The CLI asks again, in the terminal.
    Ask,
    #[serde(other)]
    Unknown,
}

/// The person's answer to a card. A viewer never sends `Unknown`: [`crate::parse_request`]
/// refuses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CardAnswer {
    Permission {
        decision: PermissionDecision,
        /// The [`PermissionOption::index`] to apply as well; only with `allow`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        option: Option<u8>,
        /// Why not, for the model to read; only with `deny`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        note: Option<String>,
    },
    /// One answer per question, in their order; or none, `isSkipped`, when the person declines
    /// to answer at all (Claude hears that they did). Skipping needs `skipQuestions`.
    Question {
        #[serde(default)]
        answers: Vec<QuestionAnswer>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_skipped: bool,
    },
    Plan {
        decision: PlanDecision,
    },
    /// Start the sub-session, or skip it.
    SubSession {
        is_started: bool,
    },
    /// Hand it to the CLI's dialog in the terminal (desktop).
    Terminal,
    #[serde(other)]
    Unknown,
}

/// Why a sub-session did not start. A word each, never with fields: a side that does not know
/// one reads it as `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SubSessionRefusal {
    /// The request was out of bounds.
    Invalid,
    /// Its folder is not shared with the account.
    Folder,
    /// The conversation has as many sub-sessions open as it may.
    Limit,
    /// The account has as many sub-sessions open as it may.
    Account,
    /// The account runs as much of Claude's own work at once as the person set.
    Busy,
    /// Too many were asked for in the account lately.
    Rate,
    /// Nested too deep.
    Depth,
    /// A worktree was asked for where there is no git repository with a commit.
    Repo,
    /// The conversation is no longer open.
    Closed,
    /// As many of the person's conversations are kept as can be, ended ones whose tab is still
    /// open included; the card's `limit` says how many. Closing a tab makes room.
    ChatLimit,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PermissionDecision {
    Allow,
    AllowSession,
    Deny,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    /// The options picked, by their labels.
    #[serde(default)]
    pub labels: Vec<String>,
    /// The person's own words instead of, or with, the options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub other: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanDecision {
    /// Go ahead, in `then`.
    Approve { then: PermissionModeId },
    /// Not yet: `note` says what to change.
    KeepPlanning {
        #[serde(default)]
        note: String,
    },
    #[serde(other)]
    Unknown,
}
