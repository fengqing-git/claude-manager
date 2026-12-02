//! Cleaning up what an earlier clean-up left, and what never had one, in the background: closed
//! tasks' worktrees and archived goals'. Only while an account's Linux that may do it runs, only
//! at the path the store recorded and only when that is one Claude Manager names after the task;
//! every doubt keeps it.

use std::path::{Path, PathBuf};

use super::gone::is_gone;
use super::{
    Cleaned, Committed, GoalGit, Keeping, LinuxRepos, Still, Swept, TaskGit, is_ours, worktree_path,
};

impl LinuxRepos {
    pub(super) async fn sweep_task(
        &self,
        goal: &GoalGit,
        task: &TaskGit,
        is_merged: bool,
        still: &Still,
    ) -> Result<Swept, String> {
        let Ok(site) = self.site_up(goal).await else {
            return Ok(Swept::NotNow);
        };
        let recorded = task.worktree.as_deref().map(PathBuf::from);
        let is_the_tasks = recorded
            .as_deref()
            .is_some_and(|path| is_ours(&site.repository, path) && is_named_after(path, &task.id));
        if !is_the_tasks {
            return Ok(Swept::Cleaned(Cleaned::kept(
                "its folder is not where this goal's are; it stays".into(),
            )));
        }
        let lock = self.lock(&goal.id);
        let _goal_held = lock.lock().await;
        let lock = self.lock(&task.id);
        let _task_held = lock.lock().await;
        // Nothing places the task until this is over.
        if !still() {
            return Ok(Swept::NotNow);
        }
        let into = goal.placed.branch.as_deref().filter(|_| is_merged);
        let keeping = match into {
            Some(_) => Keeping::Nothing,
            None => Keeping::Branch,
        };
        self.clean_held(&site, task, keeping, into)
            .await
            .map(Swept::Cleaned)
    }

    /// An archived goal's worktree: nothing is committed for anyone in it.
    pub(super) async fn sweep_goal(&self, goal: &GoalGit, still: &Still) -> Result<Swept, String> {
        let Ok(site) = self.site_up(goal).await else {
            return Ok(Swept::NotNow);
        };
        let name = format!("cm-goal-{}", goal.id);
        let worktree = worktree_path(&site.repository, &name);
        let recorded = goal.placed.worktree.as_deref().map(Path::new);
        let is_the_goals = recorded.is_some_and(|path| {
            is_ours(&site.repository, path) && path.file_name() == worktree.file_name()
        });
        let Some(branch) = goal.placed.branch.as_deref().filter(|_| is_the_goals) else {
            return Ok(Swept::Cleaned(Cleaned::kept(
                "the goal's folder is not where Claude Manager makes it; it stays".into(),
            )));
        };
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        if !still() {
            return Ok(Swept::NotNow);
        }
        match self.listed(&site, &worktree).await? {
            Some(gone) if gone.is_prunable => self.forget_gone(&site, &worktree, &gone).await?,
            Some(_) => {
                self.on_its_branch(&site, &worktree, branch).await?;
                let left = site.git().uncommitted(&worktree).await?;
                if !left.lines.is_empty() {
                    return Err("the goal's worktree has changes that are not committed".into());
                }
                if let Some(shown) = self.secrets_only_here(&site, &worktree).await? {
                    return Err(shown);
                }
                self.remove_worktree(&site, &worktree).await?;
            }
            None if is_gone(&worktree).await => {}
            None => return Err("the goal's folder is no worktree of git's any more".into()),
        }
        Ok(Swept::Cleaned(Cleaned::GONE))
    }

    /// What a task that reported left uncommitted, committed to its branch, so that the branch
    /// is what it reported.
    pub(super) async fn commit_reported(
        &self,
        goal: GoalGit,
        task: TaskGit,
        still: Still,
    ) -> Result<Committed, String> {
        let site = self.site_up(&goal).await?;
        let lock = self.lock(&task.id);
        let _held = lock.lock().await;
        if !still() {
            return Ok(Committed::default());
        }
        let (worktree, branch) = super::place::task_place(&site.repository, &task);
        if !self.is_listed(&site, &worktree).await? {
            return Ok(Committed::default());
        }
        let left = self
            .commit_leftovers(&site, &worktree, &task, &branch)
            .await?;
        Ok(Committed {
            is_committed: left.is_committed,
            left_out: left.shown(),
        })
    }
}

/// `cm-…-<task>`, or with the number an old one got when that was taken.
fn is_named_after(worktree: &Path, task: &str) -> bool {
    let Some(name) = worktree.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = match name.rsplit_once('-') {
        Some((head, number)) if number.len() == 1 && number.as_bytes()[0].is_ascii_digit() => head,
        _ => name,
    };
    name.strip_suffix(task)
        .is_some_and(|head| head.len() > "cm-".len() && head.ends_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_a_tasks_only_by_its_name() {
        let is =
            |name: &str| is_named_after(&Path::new("/r/.claude/worktrees").join(name), "t7k2a");
        assert!(is("cm-lucky-t7k2a") && is("cm-lucky-t7k2a-2"));
        for other in [
            "cm-lucky-t7k2b",
            "cm-t7k2a",
            "cm-lucky-xt7k2a",
            "t7k2a",
            "cm-lucky-t7k2a-22",
        ] {
            assert!(!is(other), "{other}");
        }
    }
}
