//! Keeping spare worktrees ready in the repositories of goals under way, as many as their projects
//! ask, in the background and only while an account's Linux runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::ApiError;
use tokio_util::sync::CancellationToken;

use crate::crew::Crew;
use crate::crew::directory::project_not_found;
use crate::crew::git::{GoalGit, GoalPlaced, managed};

/// After the daemon started: what goes on has gone on by then.
const AFTER_START: Duration = Duration::from_secs(90);
const EVERY: Duration = Duration::from_secs(5 * 60);

impl Crew {
    /// Keeps spare worktrees ready until `shutdown`.
    pub(in crate::crew) fn start_spares(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            let mut wait = AFTER_START;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(wait) => {}
                }
                // A round cut short leaves no git half done.
                let keeping = Arc::clone(&crew);
                crew.finish(async move { keeping.keep_spares_up().await })
                    .await;
                wait = EVERY;
            }
        });
    }

    /// One round over the repositories that want spares, or have some.
    pub(super) async fn keep_spares_up(&self) {
        for (goal, want) in self.spare_wants() {
            if self.is_closing() || self.state().paused.is_some() {
                return;
            }
            let Some(repository) = goal.placed.repository.clone() else {
                continue;
            };
            if want == 0 && !has_spares(PathBuf::from(repository)).await {
                continue;
            }
            if let Err(problem) = self.repos.spares(goal, want).await {
                tracing::debug!(problem, "spare worktrees could not be kept up");
            }
        }
    }

    /// How many spares each repository with a goal should have: the most any project with a
    /// goal under way there asks for.
    fn spare_wants(&self) -> Vec<(GoalGit, u32)> {
        let mut wanted: BTreeMap<String, (u32, String)> = BTreeMap::new();
        {
            let state = self.state();
            for goal in state.goals.values() {
                let Some(repository) = goal.repository.clone() else {
                    continue;
                };
                let want = state
                    .project(&goal.project)
                    .filter(|_| !goal.is_archived)
                    .map_or(0, |project| project.view.spare_worktrees);
                let entry = wanted.entry(repository).or_insert((want, goal.id.clone()));
                if want > entry.0 {
                    *entry = (want, goal.id.clone());
                }
            }
        }
        wanted
            .into_values()
            .filter_map(|(want, goal)| Some((self.goal_git(&goal).ok()?, want)))
            .collect()
    }

    /// One goal for each repository of the project's, when it keeps spares.
    pub(in crate::crew) fn spare_goals(&self, project: &str) -> Vec<GoalGit> {
        let goals: BTreeMap<String, String> = {
            let state = self.state();
            let keeps = state
                .project(project)
                .is_some_and(|project| project.view.spare_worktrees > 0);
            state
                .goals
                .values()
                .filter(|goal| keeps && goal.project == project)
                .filter_map(|goal| Some((goal.repository.clone()?, goal.id.clone())))
                .collect()
        };
        goals
            .into_values()
            .filter_map(|goal| self.goal_git(&goal).ok())
            .collect()
    }

    /// What git needs for a repository of the project's when no goal is meant; `folder` is a
    /// folder of the project's in it.
    pub(super) fn repository_git(
        &self,
        project: &str,
        folder: &Path,
        repository: &Path,
    ) -> Result<GoalGit, ApiError> {
        let state = self.state();
        let found = state
            .project(project)
            .ok_or_else(|| project_not_found(project))?;
        let repository = repository.display().to_string();
        let work_branch = state
            .goals
            .values()
            .filter(|goal| goal.repository.as_ref() == Some(&repository))
            .find_map(|goal| goal.work_branch.clone());
        Ok(GoalGit {
            id: found.view.id.clone(),
            title: found.view.name.clone().unwrap_or_default(),
            folder: folder.display().to_string(),
            folders: found.view.folders.clone(),
            placed: GoalPlaced {
                repository: Some(repository),
                work_branch,
                ..GoalPlaced::default()
            },
            is_worktree_used: false,
            keeps_merged: found.view.keep_merged_worktrees,
            accounts: found.accounts(),
        })
    }
}

async fn has_spares(repository: PathBuf) -> bool {
    tokio::task::spawn_blocking(move || managed(&repository).iter().any(|each| each.is_spare))
        .await
        .unwrap_or(false)
}
