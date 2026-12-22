//! Landing a goal: its branch into the branch its folder is on, a fast-forward once the work
//! branch was brought in. Nothing is ever pushed, and nothing uncommitted is ever touched: git
//! itself refuses to change a file the person changed.

use cm_proto::CrewLandingProblem;

use super::{GoalGit, Landed, LinuxRepos, Standing};
use crate::team::git::{Ran, failed, plain};
use crate::team::worktrees::WORKTREE_LIMIT;

const MAX_FILES: usize = 20;

impl LinuxRepos {
    pub(super) async fn land_goal(&self, goal: GoalGit) -> Result<Landed, String> {
        let site = self.site(&goal).await?;
        let lock = self.lock(&goal.id);
        let _held = lock.lock().await;
        let placed = self.goal_branch(&site, &goal).await?;
        let branch = placed.branch.clone().unwrap_or_default();
        let into = placed.work_branch.clone().ok_or(
            "the folder was on no branch when the goal started; merge the goal's branch by hand",
        )?;
        let repo = site.here();
        let blocked = |problem, mut files: Vec<String>| {
            files.truncate(MAX_FILES);
            Ok(Landed::Blocked {
                into: into.clone(),
                problem,
                files,
            })
        };
        if repo.current_branch().await?.as_deref() != Some(into.as_str()) {
            return blocked(CrewLandingProblem::BranchChanged, Vec::new());
        }
        let worktree = self.goal_worktree(&site, &goal.id, &placed).await?;
        let files = self.sync(&site, &placed, &worktree).await?;
        if !files.is_empty() {
            return blocked(CrewLandingProblem::Conflict, files);
        }
        let head = repo
            .branch_commit(&branch)
            .await?
            .ok_or("the goal's branch is gone")?;
        let at = repo
            .branch_commit(&into)
            .await?
            .ok_or("the work branch has no commit")?;
        if repo.is_ancestor(&head, &at).await? {
            return Ok(Landed::Nothing { into });
        }
        // The person may have switched branches meanwhile.
        if repo.current_branch().await?.as_deref() != Some(into.as_str()) {
            return blocked(CrewLandingProblem::BranchChanged, Vec::new());
        }
        // Read as git words it, whatever the Linux speaks.
        let ran = repo
            .run_env(
                &site.repository,
                &["merge", "--ff-only", "--no-autostash", "--quiet", &head],
                plain(),
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code != Some(0) {
            let files = in_the_way(&ran);
            if files.is_empty() {
                return Err(failed("git merge", &ran));
            }
            return blocked(CrewLandingProblem::Dirty, files);
        }
        tracing::info!(goal = goal.id, "landed a goal on its work branch");
        // The next merge makes it again.
        if !goal.is_worktree_used && self.remove_worktree(&site, &worktree).await.is_err() {
            tracing::info!(goal = goal.id, "a landed goal's worktree stays");
        }
        Ok(Landed::Done { into, commit: head })
    }

    pub(super) async fn standing_of(&self, goal: GoalGit) -> Result<Option<Standing>, String> {
        let (Some(branch), Some(into)) =
            (goal.placed.branch.clone(), goal.placed.work_branch.clone())
        else {
            return Ok(None);
        };
        let site = self.site_up(&goal).await?;
        let repo = site.here();
        let (Some(head), Some(at)) = (
            repo.branch_commit(&branch).await?,
            repo.branch_commit(&into).await?,
        ) else {
            return Ok(None);
        };
        let ran = repo
            .run(
                &site.repository,
                &["rev-list", "--count", &format!("{at}..{head}"), "--"],
                WORKTREE_LIMIT,
            )
            .await?;
        if ran.code != Some(0) {
            return Err(failed("git rev-list", &ran));
        }
        let ahead = ran.stdout.trim().parse().unwrap_or(0);
        Ok(Some(Standing {
            into,
            ahead,
            commit: head,
        }))
    }
}

/// The files git would not overwrite: the lines it indents with a tab.
fn in_the_way(ran: &Ran) -> Vec<String> {
    if !ran.stderr.contains("would be overwritten") {
        return Vec::new();
    }
    ran.stderr
        .lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|file| crate::team::stream::clean(file, 400))
        .filter(|file| !file.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_names_the_files_in_the_way() {
        let ran = |stderr: &str| Ran {
            stdout: String::new(),
            code: Some(1),
            stderr: stderr.into(),
        };
        assert_eq!(
            in_the_way(&ran(
                "error: Your local changes to the following files would be overwritten by merge:\n\ta.rs\n\tb c.rs\nPlease commit your changes or stash them before you merge.\nAborting\n"
            )),
            ["a.rs", "b c.rs"]
        );
        assert!(in_the_way(&ran("fatal: Not possible to fast-forward, aborting.")).is_empty());
    }
}
