//! Whether a task's branch may go to another goal: none of its goal's work that has not landed
//! comes along with it.

use super::{GoalGit, LinuxRepos, TaskGit};
use crate::team::git::failed;
use crate::team::integration::commands::is_commit;
use crate::team::worktrees::WORKTREE_LIMIT;

impl LinuxRepos {
    pub(super) async fn unlanded_of(
        &self,
        from: GoalGit,
        to: GoalGit,
        task: TaskGit,
    ) -> Result<bool, String> {
        // A goal not placed yet takes the branch the folder is on, as the other did.
        let Some(into) = to.placed.work_branch.or(from.placed.work_branch.clone()) else {
            return Err("its goal has no work branch yet".into());
        };
        let site = self.site_up(&from).await?;
        let repo = site.here();
        let Some(work) = repo.branch_commit(&into).await? else {
            return Err(format!("the work branch {into} is not there"));
        };
        // Where it starts (a fork's original's commit), and what it has of its goal's branch.
        let mut commits: Vec<String> = task.base.iter().chain(&task.from).cloned().collect();
        if let (Some(branch), Some(goal_branch)) = (&task.branch, &from.placed.branch)
            && let (Some(head), Some(goal_head)) = (
                repo.branch_commit(branch).await?,
                repo.branch_commit(goal_branch).await?,
            )
        {
            let ran = repo
                .run(
                    &site.repository,
                    &["merge-base", "--all", &head, &goal_head],
                    WORKTREE_LIMIT,
                )
                .await?;
            match ran.code {
                Some(0) => commits.extend(ran.stdout.split_whitespace().map(str::to_owned)),
                // Nothing in common.
                Some(1) => {}
                _ => return Err(failed("git merge-base", &ran)),
            }
        }
        if commits.is_empty() {
            return Ok(false);
        }
        if !commits.iter().all(|commit| is_commit(commit)) {
            return Err("a commit it starts from is not one git names".into());
        }
        let lacking = format!("^{work}");
        let mut args = vec!["rev-list", "--count"];
        args.extend(commits.iter().map(String::as_str));
        args.extend([lacking.as_str(), "--"]);
        let ran = repo.run(&site.repository, &args, WORKTREE_LIMIT).await?;
        if ran.code != Some(0) {
            return Err(failed("git rev-list", &ran));
        }
        let count: u64 = ran
            .stdout
            .trim()
            .parse()
            .map_err(|_| "git rev-list did not answer with a count".to_owned())?;
        Ok(count > 0)
    }
}
