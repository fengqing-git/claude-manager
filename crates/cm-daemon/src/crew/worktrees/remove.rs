//! Removing a worktree the person picked. One under way or handed in never goes; one whose work
//! is not merged only goes once the person confirmed it, and its branch stays.

use std::path::Path;
use std::sync::Arc;

use cm_proto::{
    ApiError, CrewTaskState, CrewWorktreeState, CrewWorktrees, ErrorCode, RemoveCrewWorktree,
};

use super::list::{Found, GoalOwner, Owner, entry};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::git::{Cleaned, Removal, Still, TaskGit};

fn conflict(reason: &str, message: &str) -> ApiError {
    ApiError::new(ErrorCode::Conflict, message).with_param("reason", reason)
}

fn git_said(problem: String) -> ApiError {
    ApiError::invalid_request(format!("it could not be removed: {problem}"))
        .with_param("reason", "not_now")
}

/// What stays is said; what is gone is done.
fn done(cleaned: Result<Cleaned, String>) -> Result<(), ApiError> {
    match cleaned.map_err(git_said)? {
        Cleaned { is_gone: true, .. } => Ok(()),
        Cleaned { kept, .. } => Err(git_said(kept.unwrap_or_else(|| "it stays".into()))),
    }
}

impl Crew {
    /// `crew.removeWorktree`.
    pub(in crate::crew) async fn remove_worktree(
        self: &Arc<Self>,
        params: RemoveCrewWorktree,
    ) -> Result<CrewWorktrees, ApiError> {
        let found = self
            .found_worktrees(&params.project)
            .await?
            .into_iter()
            .find(|found| found.path.display().to_string() == params.path)
            .ok_or_else(|| ApiError::not_found("worktree", &params.path))?;
        let shown = entry(&found, None);
        if matches!(
            shown.state,
            CrewWorktreeState::Active | CrewWorktreeState::HandIn
        ) {
            return Err(conflict(
                "active",
                "its task is under way or handed in; stop it, or withdraw it, first",
            ));
        }
        if !shown.is_merged && shown.state != CrewWorktreeState::Spare && !params.unmerged {
            return Err(conflict(
                "unmerged",
                "its work is not merged; confirm to remove the worktree all the same",
            ));
        }
        self.take_away(&params.project, &found).await?;
        self.worktrees.sizes.forget(&found.path);
        self.worktrees(&params.project).await
    }

    async fn take_away(self: &Arc<Self>, project: &str, found: &Found) -> Result<(), ApiError> {
        match &found.owner {
            Owner::Task(task) if task.state == CrewTaskState::Closed => {
                let is_merged = entry(found, None).is_merged;
                self.take_closed_tasks(task, &found.path, is_merged).await
            }
            Owner::Task(task) => self.take_done_tasks(&task.id, &found.path).await,
            Owner::Goal(goal) => self.take_goals(goal).await,
            Owner::Old { task, .. } => {
                self.take_other(project, found).await?;
                let (task, path) = (task.clone(), found.path.display().to_string());
                self.store
                    .call(move |store| store.forget_crew_worktree(&task, &path))
                    .await?;
                Ok(())
            }
            Owner::Spare | Owner::Unknown => self.take_other(project, found).await,
        }
    }

    /// A done task's: held so that nothing starts it meanwhile.
    async fn take_done_tasks(self: &Arc<Self>, id: &str, path: &Path) -> Result<(), ApiError> {
        let claim = self.claim(id, &[CrewTaskState::Done]).await?;
        self.check_not_pending(id)?;
        let Some(task) = self.state().tasks.get(id).cloned() else {
            return Err(ApiError::not_found("task", id));
        };
        let goal = self.goal_git(&task.goal)?;
        let removal = Removal::Task {
            task: TaskGit::of(&task),
            path: path.to_owned(),
            is_merged: false,
        };
        let still: Still = Arc::new(|| true);
        // Its work is on its branch from here on, and goes on from there.
        done(self.repos.remove(goal, removal, still).await)?;
        self.edit(id, |task| task.worktree = None);
        self.keep(id).await;
        drop(claim);
        self.publish_task(id);
        Ok(())
    }

    async fn take_closed_tasks(
        self: &Arc<Self>,
        task: &Task,
        path: &Path,
        is_merged: bool,
    ) -> Result<(), ApiError> {
        let goal = self.goal_git(&task.goal)?;
        let recorded = task.worktree.clone().unwrap_or_default();
        let still: Still = {
            let (crew, id, recorded) = (Arc::clone(self), task.id.clone(), recorded.clone());
            Arc::new(move || crew.is_nobodys(&id, &recorded))
        };
        let removal = Removal::Task {
            task: TaskGit::of(task),
            path: path.to_owned(),
            is_merged,
        };
        done(self.repos.remove(goal, removal, still).await)?;
        self.sweeps.goes(&task.id);
        self.forget_worktree(task, &recorded).await;
        Ok(())
    }

    async fn take_goals(self: &Arc<Self>, owner: &GoalOwner) -> Result<(), ApiError> {
        let id = owner.goal.clone();
        let goal = self.goal_git(&id)?;
        let still: Still = {
            let (crew, id) = (Arc::clone(self), id.clone());
            Arc::new(move || crew.is_goal_left(&id))
        };
        done(self.repos.remove(goal, Removal::Goal, still).await)?;
        self.sweeps.goes(&id);
        if let Some(goal) = self.state().goals.get_mut(&id) {
            goal.worktree = None;
        }
        self.keep_goal(&id).await
    }

    /// A spare, one of before the rewrite, or one nothing knows.
    async fn take_other(self: &Arc<Self>, project: &str, found: &Found) -> Result<(), ApiError> {
        let goal = self.repository_git(project, &found.folder, &found.repository)?;
        let still: Still = {
            let (crew, path) = (Arc::clone(self), found.path.display().to_string());
            Arc::new(move || !crew.is_a_tasks_worktree(&path))
        };
        let removal = Removal::Other {
            path: found.path.clone(),
        };
        done(self.repos.remove(goal, removal, still).await)
    }

    /// Whether an open task works at `path`: a spare may have been claimed meanwhile.
    fn is_a_tasks_worktree(&self, path: &str) -> bool {
        self.state()
            .tasks
            .values()
            .any(|task| task.worktree.as_deref() == Some(path))
    }
}
