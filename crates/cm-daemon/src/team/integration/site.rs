//! Running a project's merge and final checks on a goal's integration branch
//! (`docs/team-dispatch.md`〈檢查用的 worktree〉): in `<repository>/.claude/worktrees/cm-goal-<goal>`,
//! which only Claude Manager uses, and, for the cells of a goal's acceptance matrix that run on
//! this computer, in `cm-goal-<goal>-host` beside it (〈總驗收怎麼跑〉: each platform keeps its
//! own build output). Each is made the first time a check runs there, in the same line as
//! tasks' worktrees, by git in the account's Linux, and put at the commit to check before each
//! run.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{
    TeamCheckOutcome, TeamCheckResult, TeamCheckWhen, TeamIntegration, TeamIntegrationCheck,
    TeamIntegrationProblem, TeamMatrixResult,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::checks::sites::CheckSite;
use super::super::naming::WORKTREES;
use super::commands::Repo;
use super::record;

/// The checks worktree of goal `goal` in `repository`.
pub(super) fn checks_worktree(repository: &Path, goal: &str) -> PathBuf {
    let mut path = repository.to_owned();
    path.extend(WORKTREES.split('/'));
    path.push(format!("cm-goal-{goal}"));
    path
}

/// The worktree this computer's cells of goal `goal` run in, beside its checks worktree.
pub(super) fn host_worktree(repository: &Path, goal: &str) -> PathBuf {
    let mut path = repository.to_owned();
    path.extend(WORKTREES.split('/'));
    path.push(format!("cm-goal-{goal}-host"));
    path
}

/// Which of a goal's checks worktrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Side {
    /// `cm-goal-<goal>`: checks in the git account's Linux.
    Linux,
    /// `cm-goal-<goal>-host`: checks on this computer.
    Host,
}

/// What a run of checks found.
pub(super) struct Checked {
    pub(super) check: TeamIntegrationCheck,
    pub(super) is_passed: bool,
    /// With an acceptance matrix, each cell's result.
    pub(super) matrix: Vec<TeamMatrixResult>,
}

impl Team {
    /// Runs the project's `when` checks at `commit`; `None` when the worktree they run in could
    /// not be had (the branch says why) or the daemon stopped them (they run again next time).
    /// A project without such checks passes at once, and only a check that failed or timed out
    /// fails: one that could not run here (another platform) is not held against the work.
    pub(super) async fn check_at(
        &self,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        account: InstanceId,
        when: TeamCheckWhen,
        commit: &str,
        job: Option<&str>,
    ) -> Option<Checked> {
        let results = if self.has_checks(integration, when).await {
            let worktree = self.checks_place(integration, repo, commit).await?;
            let site = CheckSite {
                team: integration.team.clone(),
                folder: integration.repository.clone(),
                worktree,
                account,
                origin: format!("team:goal:{}", integration.goal),
                commit: commit.to_owned(),
            };
            let results = self.site_checks(&site, when).await;
            if self.integration.stop.is_cancelled() {
                return None;
            }
            record::bounded(results)
        } else {
            Vec::new()
        };
        let is_passed = !results.iter().any(record::is_failure);
        Some(Checked {
            is_passed,
            check: checked(when, commit, results, is_passed, job),
            matrix: Vec::new(),
        })
    }

    /// Runs the goal's final acceptance at `commit` (`Team::final_checks`): its matrix when it
    /// has one, else the project's final checks. `None` when a worktree it needed could not be
    /// had (the branch says why) or the daemon stopped it: it runs again next time.
    pub(super) async fn final_at(
        &self,
        integration: &mut TeamIntegration,
        account: InstanceId,
        commit: &str,
    ) -> Option<Checked> {
        let site = CheckSite {
            team: integration.team.clone(),
            folder: integration.repository.clone(),
            worktree: checks_worktree(Path::new(&integration.repository), &integration.goal),
            account,
            origin: format!("team:goal:{}", integration.goal),
            commit: commit.to_owned(),
        };
        #[cfg(all(test, unix))]
        self.pass_gate().await;
        let run = self
            .final_checks(&site, &integration.goal, &self.integration.stop)
            .await;
        if let Some(problem) = run.halted {
            tracing::warn!(
                goal = integration.goal,
                problem,
                "could not run a goal's final checks"
            );
            self.set_problem(
                integration,
                TeamIntegrationProblem::WorktreeFailed,
                Some(record::note(&problem)),
            )
            .await;
            return None;
        }
        if self.integration.stop.is_cancelled() {
            return None;
        }
        if let Some(worktree) = &run.worktree {
            let shown = worktree.display().to_string();
            if integration.worktree.as_deref() != Some(shown.as_str()) {
                integration.worktree = Some(shown);
                self.keep(integration, &[]).await;
            }
        }
        self.clear_problem(integration, TeamIntegrationProblem::WorktreeFailed)
            .await;
        let results = record::bounded(run.results);
        Some(Checked {
            check: checked(TeamCheckWhen::Final, commit, results, run.is_passed, None),
            is_passed: run.is_passed,
            matrix: run.matrix,
        })
    }

    /// Goal `goal`'s checks worktree on `side`, at `site.commit`: made when missing, else put
    /// there with tracked files as committed. Git runs in `site.account`'s Linux.
    pub(in crate::team) async fn goal_worktree(
        &self,
        site: &CheckSite,
        goal: &str,
        side: Side,
    ) -> Result<PathBuf, String> {
        let path = PathBuf::from(&site.folder);
        let repo = Repo {
            git: self.goal_git(site.account, goal),
            path: &path,
        };
        let worktree = match side {
            Side::Linux => checks_worktree(&path, goal),
            Side::Host => host_worktree(&path, goal),
        };
        self.place_checks(&repo, &worktree, &site.commit)
            .await
            .map_err(|problem| match side {
                Side::Linux => problem,
                Side::Host => format!("the worktree for this computer's checks: {problem}"),
            })?;
        Ok(worktree)
    }

    /// Whether the project lists checks that run at `when`; for the final checks, those that
    /// run after tasks do when none is marked final, or the goal's matrix has cells.
    pub(super) async fn has_checks(
        &self,
        integration: &TeamIntegration,
        when: TeamCheckWhen,
    ) -> bool {
        if when == TeamCheckWhen::Final {
            return self
                .has_final_checks(
                    &integration.team,
                    &integration.repository,
                    &integration.goal,
                )
                .await;
        }
        let (team, folder) = (integration.team.clone(), integration.repository.clone());
        let defs = self
            .store
            .call(move |store| store.team_check_defs(&team, &folder))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(code = %error.code, "could not read a project's checks");
                Vec::new()
            });
        match when {
            TeamCheckWhen::Merge => defs.iter().any(|def| def.on_merge),
            TeamCheckWhen::Final => defs.iter().any(|def| def.on_final || def.on_task),
            TeamCheckWhen::Task => defs.iter().any(|def| def.on_task),
        }
    }

    /// Part B2 runs the checks; tests say what they find.
    async fn site_checks(&self, site: &CheckSite, when: TeamCheckWhen) -> Vec<TeamCheckResult> {
        #[cfg(all(test, unix))]
        self.pass_gate().await;
        #[cfg(test)]
        if let Some(results) = self.integration.stood_in() {
            return results;
        }
        self.run_site_checks(site, when, &self.integration.stop)
            .await
    }

    /// In tests, while a gate is set, checks wait for a permit of it.
    #[cfg(all(test, unix))]
    async fn pass_gate(&self) {
        let gate = self
            .integration
            .gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(gate) = gate {
            let _ = gate.acquire().await;
        }
    }

    /// The checks worktree, at `commit`: made when missing, else put there with tracked files
    /// as committed.
    async fn checks_place(
        &self,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
        commit: &str,
    ) -> Option<PathBuf> {
        let worktree = checks_worktree(repo.path, &integration.goal);
        match self.place_checks(repo, &worktree, commit).await {
            Ok(()) => {
                let shown = worktree.display().to_string();
                if integration.worktree.as_deref() != Some(shown.as_str()) {
                    integration.worktree = Some(shown);
                    self.keep(integration, &[]).await;
                }
                self.clear_problem(integration, TeamIntegrationProblem::WorktreeFailed)
                    .await;
                Some(worktree)
            }
            Err(problem) => {
                tracing::warn!(
                    goal = integration.goal,
                    problem,
                    "could not make the checks worktree"
                );
                self.set_problem(
                    integration,
                    TeamIntegrationProblem::WorktreeFailed,
                    Some(record::note(&problem)),
                )
                .await;
                None
            }
        }
    }

    async fn place_checks(
        &self,
        repo: &Repo<'_>,
        worktree: &Path,
        commit: &str,
    ) -> Result<(), String> {
        let guest = super::super::runner::guest(worktree)?;
        if repo.git.listed_worktree(repo.path, &guest).await.is_some() {
            return repo.checkout(worktree, commit).await;
        }
        repo.git.exclude_worktrees(repo.path).await?;
        let turn = match self.worktrees.try_turn(repo.path) {
            Ok(turn) => turn,
            Err(mut waiting) => loop {
                if let Some(turn) = waiting.next().await {
                    break turn;
                }
            },
        };
        let added = repo.add_worktree(&guest, commit).await;
        drop(turn);
        added?;
        let guest_repository = super::super::runner::guest(repo.path)?;
        if repo
            .git
            .relink_worktree(repo.path, &guest, &guest_repository)
            .await
            .is_err()
        {
            tracing::warn!("could not make the checks worktree's git link relative");
        }
        Ok(())
    }
}

/// One run of checks as the branch keeps it: `passed`, else the first check that failed or
/// ran out of time, else the first that did not pass.
fn checked(
    when: TeamCheckWhen,
    commit: &str,
    results: Vec<TeamCheckResult>,
    is_passed: bool,
    job: Option<&str>,
) -> TeamIntegrationCheck {
    let outcome = if is_passed {
        TeamCheckOutcome::Passed
    } else {
        results
            .iter()
            .find(|result| record::is_failure(result))
            .or_else(|| {
                results
                    .iter()
                    .find(|result| result.outcome != TeamCheckOutcome::Passed)
            })
            .map_or(TeamCheckOutcome::Failed, |result| result.outcome)
    };
    TeamIntegrationCheck {
        when,
        commit: commit.to_owned(),
        outcome,
        results,
        job: job.map(str::to_owned),
        at: Timestamp::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checks_worktree_sits_beside_the_tasks() {
        assert_eq!(
            checks_worktree(Path::new("/Users/me/repo"), "oabc12"),
            Path::new("/Users/me/repo/.claude/worktrees/cm-goal-oabc12")
        );
        assert_eq!(
            host_worktree(Path::new("/Users/me/repo"), "oabc12"),
            Path::new("/Users/me/repo/.claude/worktrees/cm-goal-oabc12-host")
        );
    }
}
