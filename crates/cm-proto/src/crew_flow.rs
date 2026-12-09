//! A goal's flow at a glance (`crew.flow`, `docs/crew.md`〈流動〉): what reached the work branch
//! today, what waits to, how the work branch stands, and where tasks wait.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// `crew.flow`: how a goal's work flows into the work branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewFlow {
    pub goal: String,
    /// Tasks whose work reached the work branch today, and yesterday, on this computer's clock.
    pub landed_today: u32,
    pub landed_yesterday: u32,
    /// Done and not in the work branch yet: the goal's `unlanded`.
    pub queue: u32,
    /// The mean of when each of those was done: on average they wait since then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub queue_since: Option<Timestamp>,
    /// What the project's merge queue last said of the work branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<CrewBranchHealth>,
    /// Where tasks wait on their way, the most stuck first: by how long they wait in all.
    pub stages: Vec<CrewFlowStage>,
}

/// Where tasks wait on their way into the work branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewFlowStep {
    /// Not started for want of a seat, an account's quota, capacity, chats or memory.
    Start,
    /// For 駕駛員: done to look at, stopped, or asking it.
    Lead,
    /// For the person.
    You,
    /// Handed in, in the project's merge queue.
    Queue,
    /// Merged into the goal's branch, which has not landed yet.
    Land,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewFlowStage {
    pub step: CrewFlowStep,
    pub count: u32,
    /// Since when the one waiting longest there waits.
    pub oldest: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewBranchState {
    /// Its checks pass.
    Green,
    /// Its checks fail.
    Red,
}

/// The work branch as the status command of the project's merge queue last said
/// (`"branch": "green" | "red"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBranchHealth {
    pub state: CrewBranchState,
    /// When it was said.
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_flow_says_only_what_is_known() {
        let flow = CrewFlow {
            goal: "o1a2b3".into(),
            landed_today: 3,
            landed_yesterday: 7,
            queue: 0,
            queue_since: None,
            branch: Some(CrewBranchHealth {
                state: CrewBranchState::Red,
                at: Timestamp::UNIX_EPOCH,
            }),
            stages: vec![CrewFlowStage {
                step: CrewFlowStep::Queue,
                count: 2,
                oldest: Timestamp::UNIX_EPOCH,
            }],
        };
        assert_eq!(
            serde_json::to_value(&flow).unwrap(),
            json!({
                "goal": "o1a2b3",
                "landedToday": 3,
                "landedYesterday": 7,
                "queue": 0,
                "branch": {"state": "red", "at": "1970-01-01T00:00:00Z"},
                "stages": [{"step": "queue", "count": 2, "oldest": "1970-01-01T00:00:00Z"}],
            })
        );
    }
}
