//! A goal's flow at a glance (`crew.flow`): what reached the work branch today, what waits to,
//! how the work branch stands, and where tasks wait. No path and no command is in it.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::words3::{CrewBranchState, CrewFlowStep};
use crate::api::lenient::or_unknown;

/// `crew.flow`. Needs to view; the computer's app reads it again every 60 seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewFlow {
    pub goal: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFlow {
    pub goal: String,
    /// Tasks whose work reached the work branch today, and yesterday, on the computer's clock.
    #[serde(default)]
    pub landed_today: u32,
    #[serde(default)]
    pub landed_yesterday: u32,
    /// Done and not in the work branch yet.
    #[serde(default)]
    pub queue: u32,
    /// The mean of when each of those was done: on average they wait since then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_since: Option<Timestamp>,
    /// What the project's merge queue last said of the work branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<CrewBranchHealth>,
    /// Where tasks wait on their way, the most stuck first.
    #[serde(default)]
    pub stages: Vec<CrewFlowStage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFlowStage {
    #[serde(default, deserialize_with = "or_unknown")]
    pub step: CrewFlowStep,
    #[serde(default)]
    pub count: u32,
    /// Since when the one waiting longest there waits.
    pub oldest: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewBranchHealth {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewBranchState,
    /// When it was said.
    pub at: Timestamp,
}
