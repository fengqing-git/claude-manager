//! Setting a goal's matrix (`docs/team-dispatch.md`〈誰能設、限制〉): the person's
//! `teams.setGoalMatrix` and 監工's `set_matrix` both check the cells against the goal's
//! project's list and what this computer can run; 監工's also against what its team can build
//! and test on, and 監工 never weakens what the person set: its cells must keep every cell the
//! person set (it may add to them, and replace or remove its own). The same cells change
//! nothing; new ones clear the old results, and a final acceptance that passed or failed runs
//! again.

use std::collections::BTreeSet;
use std::sync::Arc;

use cm_proto::{TeamGoalMatrix, TeamMatrixCell, TeamSpeaker, WorkPlatform};
use jiff::Timestamp;

use crate::team::Team;
use crate::teams::convert::{from_word, word};
use crate::teams::matrix::{
    CellReason, CellRefusal, MatrixRefusal, announce, checked_cells, matrix_view,
    runnable_platforms, served_platforms, stored_cells,
};

/// How the store names the person as a cell's setter.
const BY_USER: &str = "user";
const BY_LEADER: &str = "leader";

impl Team {
    /// Replaces `goal`'s matrix with `cells` (none removes it), set by `by`: the person, or
    /// 監工, who may only name platforms a member of its team can build and test on, and must
    /// keep the cells the person set. The new matrix, and whether it changed.
    pub(crate) async fn set_goal_matrix(
        self: &Arc<Self>,
        goal: &str,
        cells: Vec<TeamMatrixCell>,
        by: TeamSpeaker,
    ) -> Result<(TeamGoalMatrix, bool), MatrixRefusal> {
        let record = self
            .goal_record(goal)
            .await
            .ok_or(MatrixRefusal::NotFound)?;
        let repository = self.goal_repository(&record).await;
        let list = self.project_checks(&record.team, &repository).await;
        checked_cells(&cells, &list, &runnable_platforms(), None).map_err(MatrixRefusal::Cells)?;
        let is_lead = by == TeamSpeaker::Leader;
        let owners = if is_lead {
            self.owner_cells(goal).await?
        } else {
            Vec::new()
        };
        if is_lead {
            let team = self
                .role_team(&record.team)
                .await
                .ok_or(MatrixRefusal::NotFound)?;
            let profiles = crate::teams::profiles::read(&self.store)
                .await
                .map_err(|error| MatrixRefusal::Failed(error.message))?;
            let served = served_platforms(&team, &profiles);
            lead_may_set(&cells, &owners, &served).map_err(MatrixRefusal::Cells)?;
        }
        // The person's cells stay theirs whoever names them; the rest are whoever set them now.
        let stored: Vec<_> = stored_cells(&cells)
            .into_iter()
            .zip(&cells)
            .map(|(stored, cell)| {
                let setter = if is_lead && !owners.contains(cell) {
                    BY_LEADER
                } else {
                    BY_USER
                };
                (stored, setter)
            })
            .collect();
        let id = goal.to_owned();
        let (is_changed, kept) = self
            .store
            .call(move |store| {
                let is_changed =
                    store.set_team_goal_matrix_cells(&id, &stored, Timestamp::now())?;
                Ok((is_changed, store.team_goal_matrix(&id)?))
            })
            .await
            .map_err(|error| match error.code {
                cm_proto::ErrorCode::NotFound => MatrixRefusal::NotFound,
                _ => MatrixRefusal::Failed(error.message),
            })?;
        let matrix = kept.map_or_else(
            || TeamGoalMatrix {
                team: record.team.clone(),
                goal: goal.to_owned(),
                cells: Vec::new(),
                set_by: None,
                results: Vec::new(),
                updated_at: None,
            },
            matrix_view,
        );
        if is_changed {
            tracing::info!(goal, cells = matrix.cells.len(), by = ?by, "a goal's acceptance matrix changed");
            announce(&self.events, matrix.clone());
            self.check_goal_again(goal, &repository);
        }
        Ok((matrix, is_changed))
    }
}

impl Team {
    /// The cells of `goal`'s matrix the person set.
    async fn owner_cells(&self, goal: &str) -> Result<Vec<TeamMatrixCell>, MatrixRefusal> {
        let id = goal.to_owned();
        let setters = self
            .store
            .call(move |store| store.team_goal_matrix_setters(&id))
            .await
            .map_err(|error| MatrixRefusal::Failed(error.message))?;
        Ok(setters
            .into_iter()
            .filter(|(_, set_by)| set_by == BY_USER)
            .filter_map(|(cell, _)| {
                Some(TeamMatrixCell {
                    platform: from_word(&cell.platform)?,
                    check: cell.check,
                })
            })
            .collect())
    }
}

/// What 監工 may set beyond the list's own checks: every cell the person set (`owners`) kept,
/// whatever the team can build and test on; its own cells only on a platform it serves.
fn lead_may_set(
    cells: &[TeamMatrixCell],
    owners: &[TeamMatrixCell],
    served: &BTreeSet<WorkPlatform>,
) -> Result<(), CellRefusal> {
    for (index, cell) in cells.iter().enumerate() {
        if !owners.contains(cell) && !served.contains(&cell.platform) {
            return Err(CellRefusal {
                index: Some(index),
                reason: CellReason::NoMemberForPlatform,
                message: format!(
                    "cell {}: no member of the team can build and test on {}",
                    index + 1,
                    word(&cell.platform)
                ),
            });
        }
    }
    let dropped: Vec<String> = owners
        .iter()
        .filter(|owner| !cells.contains(owner))
        .map(|owner| format!("{} / {}", word(&owner.platform), owner.check))
        .collect();
    if dropped.is_empty() {
        return Ok(());
    }
    Err(CellRefusal {
        index: None,
        reason: CellReason::OwnerCells,
        message: format!(
            "the user set {} in this goal's matrix: you can add cells and change your own, but \
             only the user removes theirs; keep them in cells",
            dropped.join(", ")
        ),
    })
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn cell(platform: WorkPlatform, check: &str) -> TeamMatrixCell {
        TeamMatrixCell {
            platform,
            check: check.into(),
        }
    }

    #[test]
    fn the_lead_keeps_the_users_cells_and_adds_where_its_team_works() {
        use WorkPlatform::{Linux, Mac};
        let owners = [cell(Mac, "e2e")];
        let linux = BTreeSet::from([Linux]);
        let refused = |cells: &[TeamMatrixCell]| {
            lead_may_set(cells, &owners, &linux).map_err(|refusal| (refusal.reason, refusal.index))
        };
        assert_eq!(
            refused(&[cell(Mac, "e2e"), cell(Linux, "unit")]),
            Ok(()),
            "the user's Mac cell stays though nobody on the team builds on Mac"
        );
        assert_eq!(refused(&[]), Err((CellReason::OwnerCells, None)));
        assert_eq!(
            refused(&[cell(Linux, "unit")]),
            Err((CellReason::OwnerCells, None))
        );
        assert_eq!(
            refused(&[cell(Mac, "e2e"), cell(Mac, "unit")]),
            Err((CellReason::NoMemberForPlatform, Some(1)))
        );
        let message = lead_may_set(&[], &owners, &linux).unwrap_err().message;
        assert!(message.contains("the user set mac / e2e"), "{message}");
        assert_eq!(
            lead_may_set(&[], &[], &linux),
            Ok(()),
            "nothing of the user's"
        );
    }
}
