//! A goal's handover page (`crew.handover`): where the goal stands as the computer keeps it,
//! which a new 駕駛員 conversation of the goal starts from, and the notes its leads wrote before a
//! planned switch.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::goal::CrewCounts;
use super::inbox::{CrewAsk, CrewAskKind};
use super::jobs::CrewJob;
use super::task::CrewTask;
use super::waits::CrewWatch;
use super::words::CrewHandoverCause;
use crate::api::lenient::or_unknown;

/// `crew.handover`. Needs to view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewHandover {
    pub goal: String,
}

/// At most [`MAX_BODY_BYTES`](crate::api::limits::MAX_BODY_BYTES): what does not fit goes from
/// the tasks first, and `more` says how many of each group are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandover {
    pub goal: String,
    /// When the computer put it together.
    pub at: Timestamp,
    /// Its tasks that are not closed, newest first, each without its `notes`; the phone groups
    /// them as it groups a goal's.
    #[serde(default)]
    pub tasks: Vec<CrewTask>,
    /// Tasks left out, by the groups of a goal's [`CrewCounts`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<CrewCounts>,
    /// What its 駕駛員 watches, timers too, the soonest due first.
    #[serde(default)]
    pub watches: Vec<CrewWatch>,
    /// Background jobs of its 駕駛員 and members that run now, newest first, as `crew.jobs`
    /// gives them.
    #[serde(default)]
    pub jobs: Vec<CrewJob>,
    /// What waits for the person, newest first.
    #[serde(default)]
    pub asks: Vec<CrewAsk>,
    /// Asks answered or dismissed today, newest first.
    #[serde(default)]
    pub answered: Vec<CrewHandoverAnswer>,
    /// Tasks merged today, newest first.
    #[serde(default)]
    pub merged: Vec<CrewHandoverMerge>,
    /// Notes its leads wrote before a planned switch, newest first, at most
    /// [`MAX_CREW_HANDOVER_NOTES`](crate::api::limits::MAX_CREW_HANDOVER_NOTES).
    #[serde(default)]
    pub notes: Vec<CrewHandoverNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned: Option<CrewHandoverPlan>,
}

/// An ask settled today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverAnswer {
    pub id: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewAskKind,
    /// The question, or the report's line: its first
    /// [`CREW_ASK_BYTES`](crate::api::limits::CREW_ASK_BYTES).
    #[serde(default)]
    pub text: String,
    /// Likewise cut; none: dismissed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    pub at: Timestamp,
}

/// A task merged today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverMerge {
    pub task: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub member_name: String,
    pub at: Timestamp,
}

/// What a 駕駛員 wrote for the one after it, asked before a planned switch. A model's words: the
/// phone says they are 駕駛員's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverNote {
    /// At most [`CREW_HANDOVER_NOTE_BYTES`](crate::api::limits::CREW_HANDOVER_NOTE_BYTES), lines
    /// that look like they hold a secret replaced with `…`.
    #[serde(default)]
    pub text: String,
    /// The name of the lead card that wrote it.
    #[serde(default)]
    pub by: String,
    pub at: Timestamp,
    /// Why the switch was planned.
    #[serde(default, deserialize_with = "or_unknown")]
    pub cause: CrewHandoverCause,
}

/// A switch planned before its 駕駛員 must stop: it waits for the note, at most until `until`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandoverPlan {
    #[serde(default, deserialize_with = "or_unknown")]
    pub cause: CrewHandoverCause,
    pub since: Timestamp,
    /// 駕駛員 was asked for its note.
    #[serde(default)]
    pub is_asked: bool,
    pub until: Timestamp,
    /// The name of the lead card that takes over; none: the same one, in a new conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}
