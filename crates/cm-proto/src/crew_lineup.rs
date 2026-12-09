//! Lineups 駕駛員 proposes for a goal (`docs/crew.md`): the member cards the project needs. The
//! person applies it as they edit it, or dismisses it; 駕駛員 hears which.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::crew::{CrewWorker, NewCrewMember};
use crate::teams::TeamActor;
use crate::teams_lineup::TeamLineupState;

/// Most cards one lineup proposes.
pub const MAX_CREW_LINEUP: usize = 24;
/// Longest reason for a card, and longest introduction, in characters.
pub const MAX_CREW_LINEUP_CHARS: usize = 300;

/// One lineup (`crew.lineups`, the `crew.lineup` event).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewLineup {
    /// See [`crate::is_lineup_id`].
    pub id: String,
    pub project: String,
    pub goal: String,
    pub conversation: String,
    /// One or two sentences, in the person's language.
    pub intro: String,
    pub cards: Vec<CrewLineupCard>,
    /// Every account and agent on this computer as it is now, for the card to offer.
    pub workers: Vec<CrewWorker>,
    pub state: TeamLineupState,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub decided_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub decided_by: Option<TeamActor>,
    /// What was applied, as edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub applied: Option<Vec<NewCrewMember>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewLineupCard {
    pub member: NewCrewMember,
    /// Why the goal needs it, one sentence.
    pub reason: String,
    /// A card of this name is in the project already; applying changes it to this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub exists: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewLineupQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewLineupTarget {
    pub lineup: String,
}

/// Applies a pending lineup as `members` says (as proposed without it): a card whose name the
/// project has is changed, others are added; none is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyCrewLineup {
    pub lineup: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub members: Option<Vec<NewCrewMember>>,
}
