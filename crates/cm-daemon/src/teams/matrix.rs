//! `teams.goalMatrices` and `teams.setGoalMatrix`: each goal's acceptance matrix (驗收矩陣,
//! `docs/team-dispatch.md`〈驗收矩陣〉) and the `teams.goalMatrix` event. The final acceptance that
//! runs it is `crate::team::matrix` (part B3); this file reads what is kept, turns it into
//! protocol types, and checks cells the same way for the person's method and 監工's
//! `set_matrix` tool.

use std::collections::{BTreeSet, HashSet};

use cm_proto::{
    ApiError, Event, LEAD_ROLE, MAX_MATRIX_CELLS, SetTeamGoalMatrix, Team, TeamCheckDef,
    TeamGoalMatrix, TeamMatrixCell, TeamMatrixResult, TeamSpeaker, TeamTarget, TeamWorkerProfile,
    WorkPlatform, is_check_id,
};
use cm_store::{TeamGoalMatrixRecord, TeamMatrixCellRecord, TeamMatrixResultRecord};

use super::convert::{from_word, word};
use super::profiles::this_platform;
use super::validate;
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// The goals of the team with a matrix, oldest first, each with its latest results.
pub(crate) async fn goal_matrices(
    daemon: &Daemon,
    params: TeamTarget,
) -> Result<Vec<TeamGoalMatrix>, ApiError> {
    validate::team_id(&params.team)?;
    if daemon.teams.get(&params.team).is_none() {
        return Err(super::team_not_found(&params.team));
    }
    read(&daemon.store, &params.team).await
}

/// The team's matrices as the store keeps them.
pub(crate) async fn read(store: &StoreHandle, team: &str) -> Result<Vec<TeamGoalMatrix>, ApiError> {
    let team = team.to_owned();
    let records = store
        .call(move |store| store.team_goal_matrices(&team))
        .await?;
    Ok(records.into_iter().map(matrix_view).collect())
}

/// `teams.setGoalMatrix`: the person replaces a goal's matrix (`docs/team-dispatch.md`〈誰能設、
/// 限制〉). The cells are checked with [`checked_cells`], without the team's platforms (the
/// person may add members later); new cells clear the old results, send `teams.goalMatrix`, and
/// run a final acceptance that passed or failed again. The same cells change nothing.
pub(crate) async fn set_goal_matrix(
    daemon: &Daemon,
    params: SetTeamGoalMatrix,
) -> Result<TeamGoalMatrix, ApiError> {
    if !cm_proto::is_goal_id(&params.goal) {
        return Err(ApiError::invalid_request("not a goal id").with_param("field", "goal"));
    }
    match daemon
        .team
        .set_goal_matrix(&params.goal, params.cells, TeamSpeaker::User)
        .await
    {
        Ok((matrix, _)) => Ok(matrix),
        Err(MatrixRefusal::NotFound) => Err(ApiError::not_found("goal", &params.goal)),
        Err(MatrixRefusal::Cells(refusal)) => Err(refusal.api_error()),
        Err(MatrixRefusal::Failed(problem)) => {
            tracing::warn!(problem, "could not keep a goal's matrix");
            Err(ApiError::internal(
                "Claude Manager could not keep the matrix",
            ))
        }
    }
}

/// Tells every client how a goal's matrix stands now (no cells: it was removed).
pub(crate) fn announce(events: &EventBus, matrix: TeamGoalMatrix) {
    events.publish(Event::TeamsGoalMatrix(Box::new(matrix)));
}

/// A goal's matrix as the protocol says it; a cell or result naming a platform or outcome this
/// daemon does not know is left out.
pub(crate) fn matrix_view(record: TeamGoalMatrixRecord) -> TeamGoalMatrix {
    TeamGoalMatrix {
        team: record.team,
        goal: record.goal,
        cells: record
            .cells
            .into_iter()
            .filter_map(|cell| {
                Some(TeamMatrixCell {
                    platform: from_word(&cell.platform)?,
                    check: cell.check,
                })
            })
            .collect(),
        set_by: record.set_by.as_deref().and_then(from_word),
        results: record.results.into_iter().filter_map(result_view).collect(),
        updated_at: record.updated_at,
    }
}

fn result_view(record: TeamMatrixResultRecord) -> Option<TeamMatrixResult> {
    Some(TeamMatrixResult {
        platform: from_word(&record.platform)?,
        check: record.check,
        outcome: from_word(&record.outcome)?,
        exit_code: record.exit_code,
        output: record.output,
        commit: record.commit,
        started_at: record.started_at,
        ended_at: record.ended_at,
    })
}

pub(crate) fn stored_cells(cells: &[TeamMatrixCell]) -> Vec<TeamMatrixCellRecord> {
    cells
        .iter()
        .map(|cell| TeamMatrixCellRecord {
            platform: word(&cell.platform),
            check: cell.check.clone(),
        })
        .collect()
}

pub(crate) fn stored_result(result: &TeamMatrixResult) -> TeamMatrixResultRecord {
    TeamMatrixResultRecord {
        platform: word(&result.platform),
        check: result.check.clone(),
        outcome: word(&result.outcome),
        exit_code: result.exit_code,
        output: result.output.clone(),
        commit: result.commit.clone(),
        started_at: result.started_at,
        ended_at: result.ended_at,
    }
}

/// Why a goal's matrix was not set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MatrixRefusal {
    /// No such goal.
    NotFound,
    Cells(CellRefusal),
    /// The store could not keep it; why, for logs.
    Failed(String),
}

/// Why cells were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellReason {
    /// More than [`MAX_MATRIX_CELLS`].
    TooMany,
    BadId,
    /// Not in the goal's project's list.
    UnknownCheck,
    /// The same platform and check twice.
    Repeated,
    /// The check names another platform to run on.
    PlatformMismatch,
    /// This computer cannot run checks there (`mac` on a Windows PC, `windows` on a Mac).
    PlatformUnavailable,
    /// 監工 only: no member of the team (監工 aside) can build and test there.
    NoMemberForPlatform,
    /// 監工 only: the cells leave out one the person set; only the person removes those.
    OwnerCells,
}

impl CellReason {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::TooMany => "too_many",
            Self::BadId => "bad_id",
            Self::UnknownCheck => "unknown_check",
            Self::Repeated => "repeated",
            Self::PlatformMismatch => "platform_mismatch",
            Self::PlatformUnavailable => "platform_unavailable",
            Self::NoMemberForPlatform => "no_member_for_platform",
            Self::OwnerCells => "owner_cells",
        }
    }
}

/// A refused matrix: the first cell at fault (none for too many), and why in English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CellRefusal {
    pub(crate) index: Option<usize>,
    pub(crate) reason: CellReason,
    pub(crate) message: String,
}

impl CellRefusal {
    /// As `teams.setGoalMatrix` answers it: `field: cells`, `index`, `reason`.
    pub(crate) fn api_error(&self) -> ApiError {
        let error = ApiError::invalid_request(self.message.clone())
            .with_param("field", "cells")
            .with_param("reason", self.reason.word());
        match self.index {
            Some(index) => error.with_param("index", index),
            None => error,
        }
    }
}

/// Checks cells against the goal's project's list (`list`), the platforms this computer can
/// run checks on (`runnable`, [`runnable_platforms`]) and, for 監工, the platforms its team can
/// build and test on (`served`, [`served_platforms`]; `None` for the person). A check that names
/// its own platform may only be on that one.
pub(crate) fn checked_cells(
    cells: &[TeamMatrixCell],
    list: &[TeamCheckDef],
    runnable: &[WorkPlatform],
    served: Option<&BTreeSet<WorkPlatform>>,
) -> Result<(), CellRefusal> {
    if cells.len() > MAX_MATRIX_CELLS {
        return Err(CellRefusal {
            index: None,
            reason: CellReason::TooMany,
            message: format!("a goal's matrix has at most {MAX_MATRIX_CELLS} cells"),
        });
    }
    let mut seen = HashSet::new();
    for (index, cell) in cells.iter().enumerate() {
        let platform = word(&cell.platform);
        let refuse = |reason, message: String| CellRefusal {
            index: Some(index),
            reason,
            message: format!("cell {}: {message}", index + 1),
        };
        if !is_check_id(&cell.check) {
            return Err(refuse(
                CellReason::BadId,
                "a check id is 1 to 32 of a-z, 0-9, - and _".to_owned(),
            ));
        }
        let Some(check) = list.iter().find(|check| check.id == cell.check) else {
            return Err(refuse(
                CellReason::UnknownCheck,
                format!(
                    "the project has no check \"{}\"; only the user adds checks",
                    cell.check
                ),
            ));
        };
        if !seen.insert((cell.platform, cell.check.as_str())) {
            return Err(refuse(
                CellReason::Repeated,
                format!("{platform} / {} is named twice", cell.check),
            ));
        }
        if let Some(own) = check.platform
            && own != cell.platform
        {
            return Err(refuse(
                CellReason::PlatformMismatch,
                format!("the check \"{}\" runs on {} only", cell.check, word(&own)),
            ));
        }
        if !runnable.contains(&cell.platform) {
            return Err(refuse(
                CellReason::PlatformUnavailable,
                format!("this computer cannot run checks on {platform}"),
            ));
        }
        if let Some(served) = served
            && !served.contains(&cell.platform)
        {
            return Err(refuse(
                CellReason::NoMemberForPlatform,
                format!("no member of the team can build and test on {platform}"),
            ));
        }
    }
    Ok(())
}

/// Where Claude Manager can run a cell: Linux (in the git account's Linux) and this computer.
pub(crate) fn runnable_platforms() -> [WorkPlatform; 2] {
    [WorkPlatform::Linux, this_platform()]
}

/// The platforms the members of `team` (監工 aside) can build and test on, by their profiles
/// (`teams.profiles`): an account Linux, and this computer's platform when its builds run here;
/// an agent this computer's.
pub(crate) fn served_platforms(
    team: &Team,
    profiles: &[TeamWorkerProfile],
) -> BTreeSet<WorkPlatform> {
    team.roles
        .iter()
        .filter(|role| role.id != LEAD_ROLE)
        .flat_map(|role| &role.members)
        .filter_map(|member| {
            profiles
                .iter()
                .find(|profile| profile.worker == member.worker)
        })
        .flat_map(|profile| profile.platforms.iter().copied())
        .collect()
}

#[cfg(test)]
#[path = "matrix_tests.rs"]
mod tests;
