//! Handing a task's branch in, and taking what the project's queue merged: the work branch brought
//! into the goal's, then the task's worktree cleaned up. Also keeps report files out of git.

use cm_proto::CrewWorkspace;

use super::merge::KEPT_MERGED;
use super::place::task_place;
use super::trees::{Confirmed, Ready};
use super::{Cleaned, GoalGit, LinuxRepos, TaskGit, is_object_id};
use crate::team::integration::commands::Merged as Tree;

/// Where members put report files, relative to the repository's top.
const REPORT_FILES: &str = ".claude/crew-files";
const MAX_SUBJECT_CHARS: usize = 72;

impl LinuxRepos {
    pub(super) async fn ready_task(&self, goal: GoalGit, task: TaskGit) -> Result<Ready, String> {
        if task.workspace == CrewWorkspace::Goal || task.branch.is_none() {
            return Ok(Ready::Nothing);
        }
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        let placed = self.goal_branch(&site, &goal).await?;
        let (worktree, branch) = task_place(&site.repository, &task);
        if self.is_listed(&site, &worktree).await? {
            let lock = self.lock(&task.id);
            let _task_held = lock.lock().await;
            self.commit_leftovers(&site, &worktree, &task, &branch)
                .await?;
        }
        let repo = site.here();
        let tip = repo
            .branch_commit(&branch)
            .await?
            .ok_or_else(|| format!("its branch {branch} is gone"))?;
        for target in [placed.branch, placed.work_branch].into_iter().flatten() {
            if let Some(head) = repo.branch_commit(&target).await?
                && repo.is_ancestor(&tip, &head).await?
            {
                return Ok(Ready::Nothing);
            }
        }
        Ok(Ready::Branch { commit: tip })
    }

    pub(super) async fn confirm_merged(
        &self,
        goal: GoalGit,
        task: TaskGit,
        commit: String,
    ) -> Result<Confirmed, String> {
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        let placed = self.goal_branch(&site, &goal).await?;
        let repo = site.here();
        let into = placed
            .work_branch
            .clone()
            .unwrap_or_else(|| "HEAD".to_owned());
        let target = match &placed.work_branch {
            Some(work) => repo.branch_commit(work).await?,
            None => repo.commit_of("HEAD").await?,
        };
        // Only an object id: what the queue says is no revision to look up.
        let found = if is_object_id(&commit) {
            repo.commit_of(&commit).await?
        } else {
            None
        };
        let (Some(found), Some(target)) = (found, target) else {
            return Ok(Confirmed::NotThere { into });
        };
        if !repo.is_ancestor(&found, &target).await? {
            return Ok(Confirmed::NotThere { into });
        }
        let worktree = self.goal_worktree(&site, &goal.id, &placed).await?;
        let files = self.sync(&site, &placed, &worktree).await?;
        if !files.is_empty() {
            return Ok(Confirmed::Conflict { into, files });
        }
        let goal_branch = placed.branch.as_deref().ok_or("the goal has no branch")?;
        let head = repo
            .branch_commit(goal_branch)
            .await?
            .ok_or("the goal's branch is gone")?;
        if !repo.is_ancestor(&found, &head).await? {
            // No work branch brought it in: the commit itself does.
            if let Tree::Conflict(listed) = repo.merge_tree(&head, &found).await? {
                return Ok(Confirmed::Conflict {
                    into,
                    files: listed.files,
                });
            }
            let message = crate::team::stream::clean(
                &format!("Merge {found} into {goal_branch}"),
                MAX_SUBJECT_CHARS,
            );
            self.merge_in(&site, &worktree, &found, &message).await?;
        }
        let cleaned = if goal.keeps_merged {
            Cleaned::kept(KEPT_MERGED.to_owned())
        } else {
            self.clean_after(&site, &task, goal_branch).await
        };
        Ok(Confirmed::Done {
            commit: found,
            cleaned,
        })
    }

    pub(super) async fn exclude_report_files(&self, goal: GoalGit) -> Result<(), String> {
        let site = self.site(&goal).await?;
        site.git()
            .exclude_folder(&site.repository, REPORT_FILES)
            .await
    }
}
