//! What waits for the person without blocking anyone: the lead's `ask_user` questions, a
//! report's line for the person, and approvals of a member's commands (`docs/crew.md`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Fewest and most options of a question of the lead's.
pub const MIN_CREW_ASK_OPTIONS: usize = 2;
pub const MAX_CREW_ASK_OPTIONS: usize = 4;
/// Longest question, in characters.
pub const MAX_CREW_ASK_CHARS: usize = 500;
/// Longest option, in characters.
pub const MAX_CREW_OPTION_CHARS: usize = 100;
/// Most questions of one goal open at once.
pub const MAX_CREW_ASKS: usize = 20;
/// Most commands a project lets its members run themselves.
pub const MAX_CREW_MEMBER_COMMANDS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewAskKind {
    /// The lead's `ask_user`.
    Question,
    /// A task report's `for_boss`.
    Report,
}

/// One open item of a goal for the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewAsk {
    pub id: String,
    pub goal: String,
    /// `report`: the task whose report it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    pub kind: CrewAskKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    /// One of `options`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub recommended: Option<String>,
    pub at: Timestamp,
}

/// `crew.answerAsk`: an option, or the person's own words; it goes to the goal's lead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewAsk {
    pub goal: String,
    pub ask: String,
    pub answer: String,
}

/// `crew.dismissAsk`: it needs no answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewAskTarget {
    pub goal: String,
    pub ask: String,
}

/// `crew.approve`: the person decides on a member's request to run a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveCrewCommand {
    pub task: String,
    /// The task's question (`CrewQuestion::id`).
    pub question: String,
    pub approve: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub note: Option<String>,
}
