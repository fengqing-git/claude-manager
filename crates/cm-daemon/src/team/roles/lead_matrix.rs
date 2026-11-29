//! 監工's `set_matrix` (`docs/team-dispatch.md`〈誰能設、限制〉): the acceptance matrix of its own
//! goal, from the project's list of checks only and on platforms its team can build and test
//! on, at most ten times an hour. The project's own final checks run whatever it sets.

use std::sync::Arc;

use cm_proto::{TeamMatrixCell, TeamSpeaker};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::matrix::MAX_LEAD_SETS_PER_HOUR;
use crate::team::tools::args::parse;
use crate::teams::convert::word;
use crate::teams::matrix::MatrixRefusal;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetMatrixArguments {
    cells: Vec<TeamMatrixCell>,
}

/// A refusal as `set_matrix` answers it: `{error, reason?, index?}`.
pub(super) struct Refused {
    pub(super) error: String,
    pub(super) reason: Option<&'static str>,
    pub(super) index: Option<usize>,
}

impl Refused {
    fn plain(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            reason: None,
            index: None,
        }
    }

    pub(super) fn body(&self) -> Value {
        let mut body = json!({"error": self.error});
        if let Some(reason) = self.reason {
            body["reason"] = json!(reason);
        }
        if let Some(index) = self.index {
            body["index"] = json!(index);
        }
        body
    }
}

const SET: &str = "Claude Manager runs these cells, and the project's own final checks no cell \
    names, once every task of the goal is merged into its integration branch; each platform \
    that fails gets a task to fix it.";

pub(super) async fn set(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, Refused> {
    let SetMatrixArguments { cells } = parse(arguments).map_err(Refused::plain)?;
    caller.admitted(team).await.map_err(Refused::plain)?;
    let goal = caller
        .lead
        .as_ref()
        .map(|lead| lead.goal.clone())
        .ok_or_else(|| Refused::plain("only a goal's lead sets its acceptance matrix"))?;
    // Only calls whose cells pass count: a refused one leaves the hour as it was.
    if !team.integration.matrices.has_room(&goal, Instant::now()) {
        return Err(Refused {
            error: format!(
                "you set this goal's matrix {MAX_LEAD_SETS_PER_HOUR} times in the last hour; \
                 try again later"
            ),
            reason: Some("rate_limited"),
            index: None,
        });
    }
    let (matrix, is_changed) = team
        .set_goal_matrix(&goal, cells, TeamSpeaker::Leader)
        .await
        .inspect(|_| team.integration.matrices.count_set(&goal, Instant::now()))
        .map_err(|refusal| match refusal {
            MatrixRefusal::NotFound => Refused::plain("this goal is gone"),
            MatrixRefusal::Cells(refused) => Refused {
                error: refused.message,
                reason: Some(refused.reason.word()),
                index: refused.index,
            },
            MatrixRefusal::Failed(_) => Refused::plain("Claude Manager could not keep the matrix"),
        })?;
    let cells: Vec<Value> = matrix
        .cells
        .iter()
        .map(|cell| json!({"platform": word(&cell.platform), "check": cell.check}))
        .collect();
    let note = match (is_changed, cells.is_empty()) {
        (false, _) => "The matrix was already so; nothing changed.",
        (true, true) => {
            "The goal has no matrix now: its final acceptance is the project's final checks."
        }
        (true, false) => SET,
    };
    Ok(json!({"cells": cells, "note": note}))
}
