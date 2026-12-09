//! What waits for the person without blocking anyone (`crew.inbox`): 駕駛員's questions with their
//! options, a report's line for the person, a member's request to run a command, and every other
//! card of the computer's 「等你決定」, each acted on with the method of its own.

use std::fmt;

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::goal::CrewWiderFolder;
use super::task::CrewText;
use super::words::words;
use super::worker::CrewWorkerName;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

words! {
    /// What a question of a goal's is.
    CrewAskKind {
        /// 駕駛員's own question to the person (`ask_user`).
        Question,
        /// A task's report has a line for the person (`for_boss`).
        Report,
    }

    /// What one card of the inbox is about; each says which of [`CrewInboxItem`]'s fields it
    /// fills.
    CrewInboxKind {
        /// A member asks the person: `task`, `id` (the question), `text`, `options`.
        Question,
        /// A member asks to run a command: `task`, `id` (the question), `text` (why), `command`.
        Approval,
        /// 駕駛員 asks: `goal`, `id` (the ask), `text`, `options`, `recommended`.
        Ask,
        /// A report's line for the person: `task`, `id` (the ask), `text`.
        Report,
        /// A goal's branch waits for the person's yes before it lands: `goal`.
        Merge,
        /// 駕駛員 merged a task in a project that asks before handing in: `task`, `command` (the
        /// hand-in command that runs on the computer once the person hands it in).
        HandIn,
        /// A proposed lineup: `goal`, `id` (the lineup), `text` (its intro).
        Lineup,
        /// An account needs a folder only the person can give: `folder`, `goal`, `task`.
        Folder,
        /// A worker is signed out: `worker`.
        SignIn,
        /// An account needs Claude Code authorized once, at the computer: `worker`.
        Authorize,
        /// An account cannot load the remote managed settings its organization requires:
        /// `worker`.
        OrgSettings,
        /// A menu of Claude Code's own holds 駕駛員's terminal: `goal`. Only at the computer.
        LeadMenu,
        /// A question card waits in 駕駛員's conversation: `goal`.
        ChatCard,
    }
}

/// A question of a goal's for the person, which blocks nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewAsk {
    pub id: String,
    pub goal: String,
    /// With `report`: the task whose report it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewAskKind,
    /// Its first [`CREW_ASK_BYTES`](crate::api::limits::CREW_ASK_BYTES).
    #[serde(default)]
    pub text: CrewText,
    /// To choose from, each at most
    /// [`CREW_ASK_OPTION_BYTES`](crate::api::limits::CREW_ASK_OPTION_BYTES); the person may
    /// write their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// One of `options`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    pub at: Timestamp,
}

/// One thing that waits for the person, as data: the phone words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewInboxItem {
    /// Stable while it waits.
    pub key: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewInboxKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The task's or the goal's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<CrewWorkerName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<CrewText>,
    /// With `approval` and `hand_in`: the command, verbatim, hidden characters named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CrewCommandText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    /// The question, ask or lineup to act on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<CrewWiderFolder>,
    pub at: Timestamp,
}

/// `crew.inbox`: everything of a project that waits for the person, oldest first, at most
/// [`MAX_CREW_INBOX`](crate::api::limits::MAX_CREW_INBOX), in pages. `crew.watch` says `inbox`
/// when it changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewInbox {
    pub project: String,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewInbox {
    pub project: String,
    #[serde(default)]
    pub items: Vec<CrewInboxItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.answerAsk`: one of the options, or the person's own words; it goes to the goal's 駕駛員.
/// The answer is the goal. `Debug` leaves the answer out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerCrewAsk {
    pub goal: String,
    pub ask: String,
    pub answer: String,
}

impl fmt::Debug for AnswerCrewAsk {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AnswerCrewAsk")
            .field("goal", &self.goal)
            .field("ask", &self.ask)
            .field("answer", &Length(self.answer.len()))
            .finish()
    }
}

/// `crew.dismissAsk`: it needs no answer (「不用回答」). The answer is the goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DismissCrewAsk {
    pub goal: String,
    pub ask: String,
}

/// `crew.approve`: the person decides on a member's request to run a command, shown whole
/// (`CrewCommandText::is_whole`); one cut is refused. The answer is the task. `Debug` leaves the
/// note out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveCrewCommand {
    pub task: String,
    /// The task's question (`CrewQuestion::id`).
    pub question: String,
    pub approve: bool,
    /// Said along with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl fmt::Debug for ApproveCrewCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApproveCrewCommand")
            .field("task", &self.task)
            .field("question", &self.question)
            .field("approve", &self.approve)
            .field("note", &self.note.as_ref().map(|note| Length(note.len())))
            .finish()
    }
}
