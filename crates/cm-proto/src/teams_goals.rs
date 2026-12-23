//! A goal's leads. See `docs/crew.md`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team_quota::TeamHandoverCause;
use crate::teams::TeamMemberName;

/// Longest first message of a goal, in bytes.
pub const MAX_GOAL_TEXT_BYTES: usize = 64 * 1024;
/// Most lead changes a goal keeps.
pub const MAX_LEAD_CHANGES: usize = 20;

/// The main conversation moved from one 駕駛員 member to the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamLeadChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from: Option<TeamMemberName>,
    pub to: TeamMemberName,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::lenient::or_none"
    )]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cause: Option<TeamHandoverCause>,
    /// The new lead could not take up the conversation and started a new one from a brief.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub context_lost: bool,
    pub at: Timestamp,
}
