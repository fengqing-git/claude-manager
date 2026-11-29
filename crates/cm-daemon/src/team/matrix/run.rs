//! Running a goal's final acceptance (`docs/team-dispatch.md`〈總驗收怎麼跑〉): phase 2's final
//! checks without a matrix; with one, every cell, Linux cells first in the git account's Linux
//! (the checks worktree `cm-goal-<goal>`), then this computer's in `cm-goal-<goal>-host`. A cell
//! that fails stops none of the others. The cells' results are kept and announced.

use std::path::PathBuf;

use cm_proto::{
    TeamCheckDef, TeamCheckOutcome, TeamCheckResult, TeamCheckWhen, TeamMatrixResult, WorkPlatform,
};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::FinalRun;
use super::cells::{self, Planned};
use crate::team::Team;
use crate::team::checks::list;
use crate::team::checks::place::{self, Runner};
use crate::team::checks::sites::CheckSite;
use crate::team::integration::Side;

impl Team {
    /// Runs `goal`'s final acceptance at `site` (the integration branch of one of its
    /// repositories, at `site.commit`). Without a matrix, the project's final checks as phase 2
    /// runs them: in order, in the checks worktree, stopping at the first failure. With one,
    /// every cell where its platform says, its results kept as the goal's; it passes only when
    /// every cell passed. The worktrees are made, or put at the commit, as they are needed.
    pub(in crate::team) async fn final_checks(
        &self,
        site: &CheckSite,
        goal: &str,
        stop: &CancellationToken,
    ) -> FinalRun {
        let list = self.project_checks(&site.team, &site.folder).await;
        let matrix = self.matrix_cells(goal, &site.folder).await;
        match cells::effective(&list, &matrix, &crate::teams::matrix::runnable_platforms()) {
            None => self.phase_two(site, goal, &list, stop).await,
            Some(planned) => self.every_cell(site, goal, planned, stop).await,
        }
    }

    /// Phase 2's final checks: those marked `final`, else `task`, in the checks worktree.
    async fn phase_two(
        &self,
        site: &CheckSite,
        goal: &str,
        list: &[TeamCheckDef],
        stop: &CancellationToken,
    ) -> FinalRun {
        if list::for_site(list, TeamCheckWhen::Final).is_empty() {
            return FinalRun {
                is_passed: true,
                ..FinalRun::default()
            };
        }
        let worktree = match self.goal_worktree(site, goal, Side::Linux).await {
            Ok(worktree) => worktree,
            Err(problem) => return FinalRun::halted(problem),
        };
        let site = CheckSite {
            worktree: worktree.clone(),
            ..site.clone()
        };
        #[cfg(test)]
        let stood_in = self.integration.stood_in();
        #[cfg(not(test))]
        let stood_in: Option<Vec<TeamCheckResult>> = None;
        let results = match stood_in {
            Some(results) => results,
            None => {
                self.run_site_checks(&site, TeamCheckWhen::Final, stop)
                    .await
            }
        };
        FinalRun {
            is_passed: !results.iter().any(is_failure),
            results,
            matrix: Vec::new(),
            worktree: Some(worktree),
            halted: None,
        }
    }

    /// Every cell: Linux's, then this computer's, each group in the cells' order.
    async fn every_cell(
        &self,
        site: &CheckSite,
        goal: &str,
        planned: Vec<Planned>,
        stop: &CancellationToken,
    ) -> FinalRun {
        let runners: Vec<Runner> = planned
            .iter()
            .map(|cell| match &cell.check {
                Some(_) => place::runner(
                    Some(cell.platform),
                    Runner::Linux(site.account),
                    Some(site.account),
                ),
                None => Runner::Nowhere(format!(
                    "the check {} is no longer in the project's list",
                    cell.id
                )),
            })
            .collect();
        let mut places: Vec<(Side, PathBuf)> = Vec::with_capacity(2);
        for side in [Side::Linux, Side::Host] {
            if !runners.iter().any(|runner| side_of(runner) == Some(side)) {
                continue;
            }
            if stop.is_cancelled() {
                return FinalRun::default();
            }
            match self.goal_worktree(site, goal, side).await {
                Ok(worktree) => places.push((side, worktree)),
                Err(problem) => return FinalRun::halted(problem),
            }
        }
        let mut ran: Vec<Option<TeamCheckResult>> = vec![None; planned.len()];
        for (side, worktree) in &places {
            for (index, (cell, runner)) in planned.iter().zip(&runners).enumerate() {
                let is_here = side_of(runner) == Some(*side);
                let Some(check) = cell.check.as_ref().filter(|_| is_here) else {
                    continue;
                };
                if stop.is_cancelled() {
                    return FinalRun::default();
                }
                match self
                    .check_once(runner, worktree.clone(), check, site.origin.clone(), stop)
                    .await
                {
                    Ok(result) => ran[index] = Some(result),
                    Err(problem) => {
                        return FinalRun::halted(format!(
                            "the check \"{}\" could not start on {}: {problem}",
                            cell.id,
                            crate::teams::convert::word(&cell.platform)
                        ));
                    }
                }
            }
        }
        if stop.is_cancelled() {
            return FinalRun::default();
        }
        let mut results = Vec::with_capacity(planned.len());
        let mut matrix = Vec::with_capacity(planned.len());
        for ((cell, runner), ran) in planned.iter().zip(&runners).zip(ran) {
            let result = ran.unwrap_or_else(|| {
                let now = Timestamp::now();
                let why = match runner {
                    Runner::Nowhere(why) => why.clone(),
                    Runner::Linux(_) | Runner::Here => "it could not run".to_owned(),
                };
                TeamCheckResult {
                    id: cell.id.clone(),
                    outcome: TeamCheckOutcome::DidNotRun,
                    exit_code: None,
                    output: why,
                    started_at: now,
                    ended_at: now,
                }
            });
            matrix.push(cell_result(cell.platform, &result, &site.commit));
            results.push(result);
        }
        self.keep_matrix_results(goal, &matrix).await;
        let worktree = places
            .iter()
            .find(|(side, _)| *side == Side::Linux)
            .map(|(_, worktree)| worktree.clone());
        FinalRun {
            is_passed: matrix
                .iter()
                .all(|result| result.outcome == TeamCheckOutcome::Passed),
            results,
            matrix,
            worktree,
            halted: None,
        }
    }

    /// Keeps one final acceptance's results as `goal`'s, in place of the last, and tells every
    /// client.
    async fn keep_matrix_results(&self, goal: &str, results: &[TeamMatrixResult]) {
        let stored: Vec<_> = results
            .iter()
            .map(crate::teams::matrix::stored_result)
            .collect();
        let id = goal.to_owned();
        let kept = self
            .store
            .call(move |store| {
                store.save_team_matrix_results(&id, &stored)?;
                store.team_goal_matrix(&id)
            })
            .await;
        match kept {
            Ok(Some(record)) => crate::teams::matrix::announce(
                &self.events,
                crate::teams::matrix::matrix_view(record),
            ),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "could not keep a goal's matrix results");
            }
        }
    }
}

/// The worktree a cell runs in: the Linux checks worktree, this computer's, or none.
fn side_of(runner: &Runner) -> Option<Side> {
    match runner {
        Runner::Linux(_) => Some(Side::Linux),
        Runner::Here => Some(Side::Host),
        Runner::Nowhere(_) => None,
    }
}

/// A check that holds the work back: it failed or ran out of time.
fn is_failure(result: &TeamCheckResult) -> bool {
    matches!(
        result.outcome,
        TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut
    )
}

/// One cell's result as the matrix keeps it.
fn cell_result(platform: WorkPlatform, result: &TeamCheckResult, commit: &str) -> TeamMatrixResult {
    TeamMatrixResult {
        platform,
        check: result.id.clone(),
        outcome: result.outcome,
        exit_code: result.exit_code,
        output: result.output.clone(),
        commit: commit.to_owned(),
        started_at: result.started_at,
        ended_at: result.ended_at,
    }
}
