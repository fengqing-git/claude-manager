//! Removing a worktree the person picked in the list. A task's keeps its work on its branch;
//! anything else goes only while it holds nothing that is not committed.

use std::path::Path;

use super::gone::is_gone;
use super::place::task_place;
use super::spare::{is_as_made, lock_name};
use super::sweep::{NOT_THE_GOALS, goals_worktree};
use super::trees::Removal;
use super::{Cleaned, GoalGit, Keeping, LinuxRepos, Site, Still, TaskGit, guest, is_ours, plain};

impl LinuxRepos {
    pub(super) async fn remove_listed(
        &self,
        goal: GoalGit,
        removal: Removal,
        still: Still,
    ) -> Result<Cleaned, String> {
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        let used_again = || Ok(Cleaned::kept("it is used again; it stays".into()));
        match removal {
            Removal::Task {
                task,
                path,
                is_merged,
            } => {
                let lock = self.lock(&task.id);
                let _task_held = lock.lock().await;
                if !still() {
                    return used_again();
                }
                self.remove_tasks(&site, &goal, &task, &path, is_merged)
                    .await
            }
            Removal::Goal => {
                let Some((worktree, branch)) = goals_worktree(&site.repository, &goal) else {
                    return Ok(Cleaned::kept(NOT_THE_GOALS.into()));
                };
                if !still() {
                    return used_again();
                }
                self.take_goal_worktree(&site, &worktree, branch).await?;
                Ok(Cleaned::GONE)
            }
            Removal::Other { path } => {
                // No task claims a spare meanwhile.
                let lock = self.lock(&lock_name(&site.repository));
                let _spares_held = lock.lock().await;
                if !still() {
                    return used_again();
                }
                self.remove_other(&site, &path).await?;
                Ok(Cleaned::GONE)
            }
        }
    }

    async fn remove_tasks(
        &self,
        site: &Site<'_>,
        goal: &GoalGit,
        task: &TaskGit,
        path: &Path,
        is_merged: bool,
    ) -> Result<Cleaned, String> {
        let (worktree, _) = task_place(&site.repository, task);
        if !is_ours(&site.repository, path) || guest(&worktree)? != guest(path)? {
            return Ok(Cleaned::kept(
                "its folder is not where this task's is; it stays".into(),
            ));
        }
        let into = goal.placed.branch.as_deref().filter(|_| is_merged);
        let keeping = match into {
            Some(_) => Keeping::Nothing,
            None => Keeping::Branch,
        };
        self.clean_held(site, task, keeping, into).await
    }

    /// A spare, or a worktree nothing knows. Its branch stays.
    async fn remove_other(&self, site: &Site<'_>, worktree: &Path) -> Result<(), String> {
        if !is_ours(&site.repository, worktree) {
            return Err("the worktree is not one Claude Manager made".into());
        }
        match self.listed(site, worktree).await? {
            Some(gone) if gone.is_prunable => self.forget_gone(site, worktree, &gone).await,
            Some(listed) if listed.lock.is_some() => {
                Err("the worktree is locked (git worktree lock); it stays".into())
            }
            Some(listed) => {
                plain::looking(worktree, crate::team::live::attach::remove).await?;
                // A spare nobody used holds no commit of its own.
                if listed.branch.is_none() && !is_as_made(worktree, listed.head.as_deref()) {
                    let head = listed.head.as_deref().unwrap_or_default();
                    if !self.is_on_a_ref(site, head).await? {
                        return Err(format!(
                            "it is on no branch, at {at}: keep those commits first (git branch <name> {at}), then remove it",
                            at = crate::team::stream::clean(head, 64)
                        ));
                    }
                }
                if !site.git().uncommitted(worktree).await?.lines.is_empty() {
                    return Err("it has changes that are not committed; it stays".into());
                }
                if let Some(shown) = self.secrets_only_here(site, worktree).await? {
                    return Err(shown);
                }
                self.remove_worktree(site, worktree).await
            }
            None if is_gone(worktree).await => Ok(()),
            None => Err("the folder is no worktree of git's; it stays".into()),
        }
    }
}
