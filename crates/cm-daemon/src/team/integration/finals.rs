//! The integration branch's final step (`docs/team-dispatch.md`〈最後總驗收〉, and with an
//! acceptance matrix 〈總驗收怎麼跑〉〈沒過〉〈監工聽到什麼〉): once every item is merged and
//! nothing of the goal is open, its final acceptance at the head (`Team::final_checks`). A pass
//! tells 監工 the user can merge the goal; a failure hands out debugging tasks, at most
//! [`MAX_FINAL_ROUNDS`] times in a row: phase 2's one for the check that failed, or with a matrix
//! one per platform whose cells failed. A matrix changed after the final acceptance passed or
//! failed runs it again.

use std::path::Path;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    MAX_FINAL_ROUNDS, TeamActivityWhat, TeamCheckOutcome, TeamCheckWhen, TeamIntegration,
    TeamIntegrationState, TeamJob, TeamMatrixResult, WorkPlatform,
};

use super::super::Team;
use super::super::stream;
use super::handout::{ended, fenced_cells};
use super::queue::Step;
use super::record;
use super::site::Checked;
use super::sync::last_job;
use super::{Key, news};

impl Team {
    /// Every item is merged and nothing of the goal is open: the final acceptance at the head.
    pub(super) async fn final_step(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        account: InstanceId,
    ) -> Step {
        let Some(head) = integration.head.clone() else {
            return Step::Halted;
        };
        if self.has_checks(integration, TeamCheckWhen::Final).await {
            integration.state = TeamIntegrationState::Checking;
            self.keep(integration, &[]).await;
        }
        let Some(Checked {
            check,
            is_passed,
            matrix,
        }) = self.final_at(integration, account, &head).await
        else {
            integration.state = TeamIntegrationState::Idle;
            self.keep(integration, &[]).await;
            return Step::Halted;
        };
        let about = last_job(integration);
        let ids: Vec<String> = check
            .results
            .iter()
            .map(|result| result.id.clone())
            .collect();
        let failed = check
            .results
            .iter()
            .find(|result| record::is_failure(result))
            .cloned();
        integration.last_check = Some(check);
        self.tell_goal(
            integration,
            TeamActivityWhat::FinalChecked { passed: is_passed },
        )
        .await;
        if is_passed {
            integration.state = TeamIntegrationState::Passed;
            integration.final_rounds = 0;
            self.keep(integration, &[]).await;
            tracing::info!(goal = integration.goal, "a goal's final checks passed");
            let count = integration.items.len();
            let work = integration.work_branch.as_deref();
            let text = if matrix.is_empty() {
                news::final_passed(count, &integration.branch, &head, &ids, work)
            } else {
                news::matrix_passed(count, &integration.branch, &head, &matrix, work)
            };
            self.tell_lead(about.as_deref(), &text).await;
            return Step::Done;
        }
        integration.state = TeamIntegrationState::Failed;
        tracing::info!(goal = integration.goal, "a goal's final checks failed");
        if !matrix.is_empty() {
            self.matrix_failed(integration, &head, &matrix, about.as_deref())
                .await;
            return Step::Done;
        }
        let Some(mut failed) = failed else {
            self.keep(integration, &[]).await;
            return Step::Done;
        };
        failed.id = stream::clean(&failed.id, 40);
        let data = super::handout::fenced_output(&failed.output);
        let how = ended(&failed);
        let round = integration.final_rounds.saturating_add(1);
        let text = if round > MAX_FINAL_ROUNDS {
            self.keep(integration, &[]).await;
            news::final_gave_up(&failed.id, &head, &how, MAX_FINAL_ROUNDS, &data)
        } else {
            integration.final_rounds = round;
            self.keep(integration, &[]).await;
            let handed = match &about {
                Some(about) => self.hand_out_fix(integration, &failed, about).await,
                None => Err("the goal has no task".to_owned()),
            };
            match &handed {
                Ok(job) => {
                    tracing::info!(job = job.id, "handed out a task to fix the final checks");
                    // The app names the fix by it.
                    if let Some(check) = integration.last_check.as_mut() {
                        check.job = Some(job.id.clone());
                    }
                    self.keep(integration, &[]).await;
                }
                Err(problem) => {
                    tracing::warn!(problem, "could not hand out a task to fix the final checks");
                }
            }
            let title = handed.as_ref().ok().map(|job| job.title.clone());
            news::final_failed(&failed.id, &head, &how, title.as_deref(), &data)
        };
        self.tell_lead(about.as_deref(), &text).await;
        Step::Done
    }

    /// The matrix failed at `head`: one debugging task per platform with a cell that failed or
    /// ran out of time (none for cells that did not run: a member cannot fix those), unless the
    /// final checks failed [`MAX_FINAL_ROUNDS`] times in a row already; 監工 hears what failed
    /// where.
    async fn matrix_failed(
        self: &Arc<Self>,
        integration: &mut TeamIntegration,
        head: &str,
        matrix: &[TeamMatrixResult],
        about: Option<&str>,
    ) {
        let failing = failing_platforms(matrix);
        let shown: Vec<&TeamMatrixResult> = failing
            .iter()
            .flat_map(|(_, cells)| cells.iter().copied())
            .collect();
        let data = if shown.is_empty() {
            String::new()
        } else {
            fenced_cells(&shown)
        };
        let gone = self.gone_checks(integration, matrix).await;
        let round = integration.final_rounds.saturating_add(1);
        if round > MAX_FINAL_ROUNDS {
            self.keep(integration, &[]).await;
            let text = news::matrix_gave_up(head, matrix, MAX_FINAL_ROUNDS, &gone, &data);
            self.tell_lead(about, &text).await;
            return;
        }
        integration.final_rounds = round;
        self.keep(integration, &[]).await;
        let mut handed: Vec<TeamJob> = Vec::new();
        let mut not_handed: Vec<WorkPlatform> = Vec::new();
        for (platform, cells) in &failing {
            let made = match about {
                Some(about) => {
                    self.hand_out_platform_fix(integration, *platform, cells, about)
                        .await
                }
                None => Err("the goal has no task".to_owned()),
            };
            match made {
                Ok(job) => {
                    tracing::info!(job = job.id, "handed out a task to fix the final checks");
                    handed.push(job);
                }
                Err(problem) => {
                    tracing::warn!(problem, "could not hand out a task to fix the final checks");
                    not_handed.push(*platform);
                }
            }
        }
        // The app names the first fix by it; the others carry their platform.
        if let Some(first) = handed.first()
            && let Some(check) = integration.last_check.as_mut()
        {
            check.job = Some(first.id.clone());
            self.keep(integration, &[]).await;
        }
        let titles: Vec<String> = handed.iter().map(|job| job.title.clone()).collect();
        let text = news::matrix_failed(head, matrix, &titles, &not_handed, &gone, &data);
        self.tell_lead(about, &text).await;
    }

    /// The checks of `matrix` the project's list no longer has.
    async fn gone_checks(
        &self,
        integration: &TeamIntegration,
        matrix: &[TeamMatrixResult],
    ) -> Vec<String> {
        let list = self
            .project_checks(&integration.team, &integration.repository)
            .await;
        let mut gone: Vec<String> = Vec::new();
        for result in matrix {
            if result.outcome == TeamCheckOutcome::DidNotRun
                && !list.iter().any(|check| check.id == result.check)
                && !gone.contains(&result.check)
            {
                gone.push(result.check.clone());
            }
        }
        gone
    }

    /// Goal `goal`'s matrix changed: when its final acceptance in `repository` passed or
    /// failed, it runs again now, without its count of failures in a row starting over (a new
    /// matrix is no way around the limit). A branch that landed waits for the next merge.
    pub(in crate::team) fn check_goal_again(self: &Arc<Self>, goal: &str, repository: &str) {
        let key = Key {
            goal: goal.to_owned(),
            repository: repository.to_owned(),
        };
        let team = Arc::clone(self);
        // A final acceptance under way holds the branch: this waits for it, not the caller.
        tokio::spawn(async move {
            {
                let lock = team.integration.lock(&key);
                let _held = lock.lock().await;
                let Ok(Some(mut integration)) = team.read_integration(&key).await else {
                    return;
                };
                if !matches!(
                    integration.state,
                    TeamIntegrationState::Passed | TeamIntegrationState::Failed
                ) {
                    return;
                }
                tracing::info!(
                    goal = key.goal,
                    "a goal's final checks run again for its new matrix"
                );
                integration.state = TeamIntegrationState::Idle;
                integration.last_check = None;
                team.keep(&mut integration, &[]).await;
            }
            team.wake_integration(&key);
        });
    }

    /// Takes the goal's checks worktrees away (the branch stays): the Linux one the branch
    /// names, and this computer's when it is there. Changes the branch when one went.
    pub(super) async fn remove_goal_worktrees(
        &self,
        integration: &mut TeamIntegration,
        repo: &super::commands::Repo<'_>,
    ) -> bool {
        let mut is_changed = false;
        if let Some(worktree) = integration.worktree.clone() {
            match self
                .remove_checks_worktree(&repo.git, repo.path, Path::new(&worktree))
                .await
            {
                Ok(()) => {
                    integration.worktree = None;
                    is_changed = true;
                }
                Err(problem) => {
                    tracing::warn!(
                        goal = integration.goal,
                        problem,
                        "could not remove a goal's checks worktree"
                    );
                }
            }
        }
        let host = super::site::host_worktree(repo.path, &integration.goal);
        if tokio::fs::try_exists(&host).await.unwrap_or(false)
            && let Err(problem) = self
                .remove_checks_worktree(&repo.git, repo.path, &host)
                .await
        {
            tracing::warn!(
                goal = integration.goal,
                problem,
                "could not remove the worktree of a goal's checks on this computer"
            );
        }
        is_changed
    }
}

/// The platforms with a cell that failed or ran out of time, in the order of their first such
/// cell, each with those cells.
fn failing_platforms(matrix: &[TeamMatrixResult]) -> Vec<(WorkPlatform, Vec<&TeamMatrixResult>)> {
    let mut failing: Vec<(WorkPlatform, Vec<&TeamMatrixResult>)> = Vec::new();
    for result in matrix.iter().filter(|result| {
        matches!(
            result.outcome,
            TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut
        )
    }) {
        match failing
            .iter_mut()
            .find(|(platform, _)| *platform == result.platform)
        {
            Some((_, cells)) => cells.push(result),
            None => failing.push((result.platform, vec![result])),
        }
    }
    failing
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    fn result(platform: WorkPlatform, check: &str, outcome: TeamCheckOutcome) -> TeamMatrixResult {
        TeamMatrixResult {
            platform,
            check: check.into(),
            outcome,
            exit_code: None,
            output: String::new(),
            commit: "c".repeat(40),
            started_at: Timestamp::UNIX_EPOCH,
            ended_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn each_platform_that_failed_gets_one_task_in_the_order_it_failed() {
        use TeamCheckOutcome::{DidNotRun, Failed, Passed, TimedOut};
        use WorkPlatform::{Linux, Mac};
        let matrix = [
            result(Mac, "e2e", Failed),
            result(Linux, "unit", TimedOut),
            result(Linux, "lint", Passed),
            result(Linux, "gone", DidNotRun),
            result(Mac, "ui", Failed),
        ];
        let failing: Vec<(WorkPlatform, Vec<&str>)> = failing_platforms(&matrix)
            .into_iter()
            .map(|(platform, cells)| {
                (
                    platform,
                    cells.iter().map(|cell| cell.check.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            failing,
            [(Mac, vec!["e2e", "ui"]), (Linux, vec!["unit"])],
            "a cell that did not run asks for no task"
        );
    }
}
