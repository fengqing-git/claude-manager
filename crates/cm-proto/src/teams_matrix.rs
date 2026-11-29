//! A goal's acceptance matrix (驗收矩陣, `docs/team-dispatch.md`〈驗收矩陣〉): which checks of its
//! project's list must pass on which platform before the goal's integration branch passes its
//! final acceptance. The person sets it (`teams.setGoalMatrix`); 監工 may too with its
//! `set_matrix` tool, only from the project's list and only on platforms its team can work on.
//! Linux cells run in the git account's Linux, Mac and Windows cells on this computer.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TeamCheckOutcome;
use crate::team_live::TeamSpeaker;
use crate::teams_dispatch::WorkPlatform;

/// Most cells one goal's matrix has.
pub const MAX_MATRIX_CELLS: usize = 16;

/// One cell: a check of the project's list (its id) that must pass on `platform`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamMatrixCell {
    pub platform: WorkPlatform,
    /// See [`crate::is_check_id`].
    pub check: String,
}

/// The latest run of one cell of a goal's final acceptance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMatrixResult {
    pub platform: WorkPlatform,
    pub check: String,
    /// Only `passed` counts as passed.
    pub outcome: TeamCheckOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub exit_code: Option<i32>,
    /// The end of what it printed, at most [`crate::MAX_CHECK_RESULT_OUTPUT_BYTES`]; why it did
    /// not run, for `did_not_run`.
    #[serde(default)]
    pub output: String,
    /// The integration branch's commit it ran on; a result whose commit is not the branch's
    /// `head` is from before the latest merge.
    pub commit: String,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

/// One goal's acceptance matrix with the latest result of each cell: `teams.goalMatrices`,
/// `teams.setGoalMatrix` and the `teams.goalMatrix` event. A goal without one has none of these
/// (its final acceptance is the project's own final checks, `docs/team-dispatch.md`〈最後總
/// 驗收〉); the event with no cells says the goal's matrix was removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamGoalMatrix {
    pub team: String,
    pub goal: String,
    /// In order, at most [`MAX_MATRIX_CELLS`], no cell twice.
    #[serde(default)]
    pub cells: Vec<TeamMatrixCell>,
    /// Who set it last: `user` or `leader`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub set_by: Option<TeamSpeaker>,
    /// The latest final acceptance, in the order it ran: the cells first, then the project's
    /// final checks no cell names (each where it runs by itself). Cleared when the cells change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamMatrixResult>>"))]
    pub results: Vec<TeamMatrixResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub updated_at: Option<Timestamp>,
}

/// Parameters of `teams.setGoalMatrix`: the person replaces a goal's matrix; no cells removes
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamGoalMatrix {
    pub goal: String,
    #[serde(default)]
    pub cells: Vec<TeamMatrixCell>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_matrix_names_checks_per_platform() {
        let set: SetTeamGoalMatrix = serde_json::from_value(json!({
            "goal": "oaaaaa",
            "cells": [
                {"platform": "linux", "check": "unit"},
                {"platform": "mac", "check": "e2e"},
            ],
        }))
        .unwrap();
        assert_eq!(set.cells[1].platform, WorkPlatform::Mac);
        assert!(
            serde_json::from_value::<TeamMatrixCell>(
                json!({"platform": "mac", "check": "e2e", "command": "rm -rf /"})
            )
            .is_err(),
            "a cell never carries a command"
        );
        let cleared: SetTeamGoalMatrix = serde_json::from_value(json!({"goal": "oaaaaa"})).unwrap();
        assert!(cleared.cells.is_empty());
    }

    #[test]
    fn a_matrix_without_results_leaves_them_out() {
        let at = Timestamp::from_second(1_800_000_000).unwrap();
        let matrix = TeamGoalMatrix {
            team: "gaaaaa".into(),
            goal: "oaaaaa".into(),
            cells: vec![TeamMatrixCell {
                platform: WorkPlatform::Linux,
                check: "unit".into(),
            }],
            set_by: Some(TeamSpeaker::Leader),
            results: Vec::new(),
            updated_at: Some(at),
        };
        let value = serde_json::to_value(&matrix).unwrap();
        assert_eq!(
            value,
            json!({
                "team": "gaaaaa",
                "goal": "oaaaaa",
                "cells": [{"platform": "linux", "check": "unit"}],
                "setBy": "leader",
                "updatedAt": "2027-01-15T08:00:00Z",
            })
        );
        let result = TeamMatrixResult {
            platform: WorkPlatform::Mac,
            check: "e2e".into(),
            outcome: TeamCheckOutcome::TimedOut,
            exit_code: None,
            output: "…".into(),
            commit: "c".repeat(40),
            started_at: at,
            ended_at: at,
        };
        let back: TeamMatrixResult =
            serde_json::from_value(serde_json::to_value(&result).unwrap()).unwrap();
        assert_eq!(back, result);
    }
}
