//! Taking a task's work into its goal's branch: leftovers committed, the work branch brought in,
//! the merge in the goal's worktree. A conflict leaves everything as it was.

use std::path::Path;

use cm_proto::CrewWorkspace;

use super::leftovers::Leftovers;
use super::place::task_place;
use super::{Cleaned, GoalGit, GoalPlaced, Keeping, LinuxRepos, Merged, Site, TaskGit};
use crate::team::integration::commands::Merged as Tree;
use crate::team::worktrees::WORKTREE_LIMIT;

const MAX_SUBJECT_CHARS: usize = 72;
/// Why a merged task's worktree is still there when the project keeps them.
pub(super) const KEPT_MERGED: &str = "its worktree is kept: the project keeps merged worktrees";

impl LinuxRepos {
    pub(super) async fn merge_task(&self, goal: GoalGit, task: TaskGit) -> Result<Merged, String> {
        if task.workspace == CrewWorkspace::Goal || task.branch.is_none() {
            return Ok(Merged::Nothing(Cleaned::GONE));
        }
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        let placed = self.goal_branch(&site, &goal).await?;
        let worktree = self.goal_worktree(&site, &goal.id, &placed).await?;
        let (task_worktree, branch) = task_place(&site.repository, &task);
        let left = if self.is_listed(&site, &task_worktree).await? {
            let lock = self.lock(&task.id);
            let _task_held = lock.lock().await;
            let left = self
                .commit_leftovers(&site, &task_worktree, &task, &branch)
                .await?;
            Some(left)
        } else {
            None
        };
        let goal_branch = placed.branch.as_deref().unwrap_or_default();
        let files = self.sync(&site, &placed, &worktree).await?;
        if !files.is_empty() {
            // The goal's own merges go on; landing says what is in the way.
            tracing::info!(goal = goal.id, "the work branch conflicts with the goal's");
        }
        let repo = site.here();
        let tip = repo
            .branch_commit(&branch)
            .await?
            .ok_or_else(|| format!("its branch {branch} is gone"))?;
        let head = repo
            .branch_commit(goal_branch)
            .await?
            .ok_or("the goal's branch is gone")?;
        if repo.is_ancestor(&tip, &head).await? {
            let cleaned = self.clean_merged(&site, &task, goal_branch, left).await;
            return Ok(Merged::Nothing(cleaned));
        }
        if let Tree::Conflict(listed) = repo.merge_tree(&head, &tip).await? {
            return Ok(Merged::Conflict(listed.files));
        }
        let message = crate::team::stream::clean(
            &format!("{} ({})", task.title, task.member),
            MAX_SUBJECT_CHARS,
        );
        self.merge_in(&site, &worktree, &tip, &message).await?;
        let commit = repo
            .branch_commit(goal_branch)
            .await?
            .ok_or("the goal's branch is gone")?;
        tracing::info!(
            goal = goal.id,
            task = task.id,
            "merged a task into its goal"
        );
        let cleaned = if goal.keeps_merged {
            Cleaned::kept(KEPT_MERGED.to_owned())
        } else {
            self.clean_merged(&site, &task, goal_branch, left).await
        };
        Ok(Merged::Done { commit, cleaned })
    }

    /// Merges `commit` in `worktree` (a worktree on the branch merged into); undone when git
    /// will not.
    pub(super) async fn merge_in(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        commit: &str,
        message: &str,
    ) -> Result<(), String> {
        let repo = site.repo(worktree);
        let merged = repo.merge_commit(commit, message).await;
        if merged.is_err() {
            let _ = repo
                .run(worktree, &["merge", "--abort"], WORKTREE_LIMIT)
                .await;
        }
        merged
    }

    pub(super) async fn clean_after(
        &self,
        site: &Site<'_>,
        task: &TaskGit,
        goal_branch: &str,
    ) -> Cleaned {
        self.clean_merged(site, task, goal_branch, None).await
    }

    /// Like [`Self::clean_after`]; `left`: what committing the worktree's leftovers found in
    /// this merge, if it did.
    async fn clean_merged(
        &self,
        site: &Site<'_>,
        task: &TaskGit,
        goal_branch: &str,
        left: Option<Leftovers>,
    ) -> Cleaned {
        self.clean_task(site, task, Keeping::Nothing, Some(goal_branch), left)
            .await
            .unwrap_or_else(|problem| {
                tracing::warn!(task = task.id, "could not clean up a merged task");
                Cleaned::kept(format!("its worktree could not be removed: {problem}"))
            })
    }

    pub(super) async fn is_listed(&self, site: &Site<'_>, worktree: &Path) -> Result<bool, String> {
        let listed = self.listed(site, worktree).await?;
        Ok(listed.is_some_and(|listed| !listed.is_prunable))
    }

    /// Brings the work branch's new commits into the goal's; the files in conflict when it
    /// cannot, and the goal's branch is as it was then.
    pub(super) async fn sync(
        &self,
        site: &Site<'_>,
        placed: &GoalPlaced,
        worktree: &Path,
    ) -> Result<Vec<String>, String> {
        let (Some(work), Some(branch)) = (&placed.work_branch, &placed.branch) else {
            return Ok(Vec::new());
        };
        let repo = site.here();
        let Some(commit) = repo.branch_commit(work).await? else {
            return Ok(Vec::new());
        };
        let head = repo
            .branch_commit(branch)
            .await?
            .ok_or("the goal's branch is gone")?;
        if repo.is_ancestor(&commit, &head).await? {
            return Ok(Vec::new());
        }
        if repo.is_ancestor(&head, &commit).await? {
            site.repo(worktree).merge_fast_forward(&commit).await?;
            return Ok(Vec::new());
        }
        if let Tree::Conflict(listed) = repo.merge_tree(&head, &commit).await? {
            return Ok(listed.files);
        }
        let message =
            crate::team::stream::clean(&format!("Merge {work} into {branch}"), MAX_SUBJECT_CHARS);
        self.merge_in(site, worktree, &commit, &message).await?;
        Ok(Vec::new())
    }
}
