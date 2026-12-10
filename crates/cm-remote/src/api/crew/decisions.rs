//! A project's decisions (`crew.decisions`): what its 駕駛員 asked the person and the lines of its
//! reports for the person, and how each was answered or let go, newest first. Approvals of
//! commands are not among them.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::inbox::CrewAskKind;
use super::words::CrewSpeaker;
use super::words3::CrewUrgency;
use crate::api::lenient::or_unknown;

/// `crew.decisions`. Needs to view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDecisionsQuery {
    pub project: String,
    /// Only one goal's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// In the question, its options, the answer or the goal's title, case aside: at most
    /// [`MAX_CREW_DECISION_QUERY_CHARS`](crate::api::limits::MAX_CREW_DECISION_QUERY_CHARS),
    /// on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The `next` of the page before, as the computer gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// A page of at most [`CREW_PAGE_BYTES`](crate::api::limits::CREW_PAGE_BYTES).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDecisions {
    pub project: String,
    #[serde(default)]
    pub decisions: Vec<CrewDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// An ask the person answered or let go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDecision {
    pub id: String,
    pub goal: String,
    /// The goal's title.
    #[serde(default)]
    pub title: String,
    /// With `report`: the task whose report it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewAskKind,
    /// Its first [`CREW_ASK_BYTES`](crate::api::limits::CREW_ASK_BYTES).
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    pub urgency: Option<CrewUrgency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Timestamp>,
    /// What was answered, likewise cut; none when it was let go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// Who answered or let it go.
    #[serde(default, deserialize_with = "or_unknown")]
    pub by: CrewSpeaker,
    /// When it was asked, and when it was answered or let go.
    pub asked_at: Timestamp,
    pub at: Timestamp,
}
