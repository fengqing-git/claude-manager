//! What waits for the person without blocking anyone: the lead's `ask_user` questions, a
//! report's line for the person, and approvals of a member's commands (`docs/crew.md`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{CrewSpeaker, PluginActor};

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
/// Soonest and latest due time of a question of the lead's, in minutes from when it asks.
pub const MIN_CREW_ASK_DUE_MINUTES: u32 = 5;
pub const MAX_CREW_ASK_DUE_MINUTES: u32 = 7 * 24 * 60;
/// Most decisions on one page of `crew.decisions`.
pub const MAX_CREW_DECISION_PAGE: u32 = 100;
/// Most folders a project lets its members read without asking, and the longest path of one.
pub const MAX_CREW_READ_FOLDERS: usize = 16;
pub const MAX_CREW_FOLDER_CHARS: usize = 1024;
/// Longest summary of a command a member asks to run, in characters.
pub const MAX_CREW_COMMAND_SUMMARY_CHARS: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewAskKind {
    /// The lead's `ask_user`.
    Question,
    /// A task report's `for_boss`.
    Report,
    /// Another goal's lead opened this goal; `text` is that goal's title. Dismissing it is all.
    NewGoal,
}

/// How soon the lead needs an answer; what waits for the person goes in this order, then oldest
/// first.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewUrgency {
    High,
    #[default]
    Normal,
    Low,
}

impl CrewUrgency {
    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

/// How near a question's due time is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewDueStage {
    Soon,
    Overdue,
}

/// The latest reminder of a question's due time the person had.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDueReminder {
    pub stage: CrewDueStage,
    pub at: Timestamp,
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
    #[serde(
        default,
        skip_serializing_if = "CrewUrgency::is_normal",
        deserialize_with = "crate::lenient::or_default"
    )]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<CrewUrgency>"))]
    pub urgency: CrewUrgency,
    /// By when the lead needs the answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub due: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reminded: Option<CrewDueReminder>,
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
    /// With `approve`: the same command, asked again by the task, is approved at once until the
    /// task closes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub always: bool,
}

/// `crew.decisions`: the project's questions and reports' lines the person answered or
/// dismissed, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDecisionsQuery {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// In the question, its options, the answer or the goal's title, case aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
    /// 1–[`MAX_CREW_DECISION_PAGE`]; 50 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// An ask the person answered or dismissed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDecision {
    pub id: String,
    pub goal: String,
    /// The goal's title.
    pub title: String,
    /// `report`: the task whose report it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    pub kind: CrewAskKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub recommended: Option<String>,
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<CrewUrgency>"))]
    pub urgency: CrewUrgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub due: Option<Timestamp>,
    /// What was answered; none when it was dismissed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub answer: Option<String>,
    /// Who answered or dismissed it.
    pub by: CrewSpeaker,
    /// With `by` `plugin`: which plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plugin: Option<PluginActor>,
    /// When it was asked.
    pub asked_at: Timestamp,
    /// When it was answered or dismissed.
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDecisionPage {
    pub decisions: Vec<CrewDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
}
