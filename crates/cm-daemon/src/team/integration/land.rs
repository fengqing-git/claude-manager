//! `teams.landGoal` (`docs/team-dispatch.md`〈合到工作分支〉): the person merges a goal's
//! integration branch into the branch its folder is on. Only from the app or `cm`; 監工's tools
//! have no such thing. A folder on another branch, with uncommitted changes, or whose branch
//! would conflict is refused and left exactly as it was; nothing is ever pushed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_proto::{
    ApiError, TeamActivityWhat, TeamIntegration, TeamIntegrationProblem, TeamIntegrationState,
    TeamLanding,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::stream;
use super::Key;
use super::commands::{Listed, Merged, Repo};

const MAX_TITLE_CHARS: usize = 72;

fn refused(reason: &str, message: &str) -> ApiError {
    ApiError::invalid_request(message).with_param("reason", reason)
}

fn git_failed(problem: &str) -> ApiError {
    refused(
        "git_failed",
        &format!("git failed: {}", stream::clean(problem, 300)),
    )
}

/// A refusal that names files: `files` one a line, and `count` when there were more.
fn with_files(error: ApiError, listed: &Listed) -> ApiError {
    let error = error.with_param("files", listed.files.join("\n"));
    if listed.total > listed.files.len() {
        error.with_param("count", listed.total)
    } else {
        error
    }
}

impl Team {
    /// Merges the integration branch of `goal` in `repository` into the folder's work branch:
    /// a fast-forward when it can be, else a merge commit.
    pub(crate) async fn land_goal(
        self: &Arc<Self>,
        goal: &str,
        repository: &str,
    ) -> Result<TeamIntegration, ApiError> {
        let key = Key {
            goal: goal.to_owned(),
            repository: repository.to_owned(),
        };
        let lock = self.integration.lock(&key);
        let busy = || {
            refused(
                "busy",
                "the integration branch is merging or checking; try again when it is done",
            )
        };
        let Ok(_held) = Arc::clone(&lock).try_lock_owned() else {
            return Err(busy());
        };
        let mut integration = self
            .read_integration(&key)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| ApiError::not_found("integration branch", goal))?;
        if matches!(
            integration.state,
            TeamIntegrationState::Merging | TeamIntegrationState::Checking
        ) {
            return Err(busy());
        }
        let work = integration.work_branch.clone().ok_or_else(|| {
            refused(
                "no_work_branch",
                "the folder was on no branch when the goal started; merge the integration branch by hand",
            )
        })?;
        let account = self
            .goal_git_account(&integration.team, goal, Path::new(repository))
            .await
            .ok_or_else(|| {
                refused(
                    "no_git_account",
                    "no account of the team can change the repository's folder",
                )
            })?;
        self.linux
            .prepare(account)
            .await
            .map_err(|problem| git_failed(&problem))?;
        let path = PathBuf::from(repository);
        let repo = Repo {
            git: self.goal_git(account, goal),
            path: &path,
        };
        let head = repo
            .branch_commit(&integration.branch)
            .await
            .map_err(|problem| git_failed(&problem))?
            .ok_or_else(|| git_failed("the integration branch is gone"))?;
        let current = repo
            .current_branch()
            .await
            .map_err(|problem| git_failed(&problem))?;
        if current.as_deref() != Some(work.as_str()) {
            return Err(refused(
                "branch_changed",
                &format!("the folder is no longer on {work}; switch it back to {work} first"),
            )
            .with_param("branch", current.unwrap_or_default()));
        }
        let dirty = repo
            .dirty_files()
            .await
            .map_err(|problem| git_failed(&problem))?;
        if dirty.total > 0 {
            return Err(with_files(
                refused(
                    "dirty",
                    "the folder has changes that are not committed; commit or stash them first",
                ),
                &dirty,
            ));
        }
        let at = repo
            .branch_commit(&work)
            .await
            .map_err(|problem| git_failed(&problem))?
            .ok_or_else(|| git_failed("the work branch has no commit"))?;
        if repo
            .is_ancestor(&head, &at)
            .await
            .map_err(|problem| git_failed(&problem))?
        {
            return Err(refused(
                "nothing_to_land",
                &format!("{work} has everything of {} already", integration.branch),
            ));
        }
        if let Merged::Conflict(listed) = repo
            .merge_tree(&at, &head)
            .await
            .map_err(|problem| git_failed(&problem))?
        {
            return Err(with_files(
                refused(
                    "conflict",
                    &format!(
                        "{} conflicts with {work}; nothing was changed",
                        integration.branch
                    ),
                ),
                &listed,
            ));
        }
        let is_fast_forward = repo
            .is_ancestor(&at, &head)
            .await
            .map_err(|problem| git_failed(&problem))?;
        if is_fast_forward {
            repo.merge_fast_forward(&head)
                .await
                .map_err(|problem| git_failed(&problem))?;
        } else {
            let title = self.goal_title(goal).await;
            let message = stream::clean(
                &format!("Merge {}: {title}", integration.branch),
                MAX_TITLE_CHARS,
            );
            repo.merge_commit(&head, &message)
                .await
                .map_err(|problem| git_failed(&problem))?;
        }
        tracing::info!(
            goal,
            is_fast_forward,
            "the person merged a goal's integration branch"
        );
        let landed_at = repo
            .branch_commit(&work)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| head.clone());
        // The merge commit goes on the integration branch too: the next round starts from it.
        if landed_at != head
            && repo
                .move_branch(
                    &integration.branch,
                    &landed_at,
                    &head,
                    "Claude Manager: landed",
                )
                .await
                .unwrap_or(false)
        {
            integration.head = Some(landed_at.clone());
        } else {
            integration.head = Some(head.clone());
        }
        integration.synced = Some(landed_at);
        integration.state = TeamIntegrationState::Landed;
        integration.landed = Some(TeamLanding {
            into: work.clone(),
            commit: head,
            is_fast_forward,
            at: Timestamp::now(),
        });
        if integration.problem == Some(TeamIntegrationProblem::SyncConflict) {
            integration.problem = None;
            integration.note = None;
        }
        self.remove_goal_worktrees(&mut integration, &repo).await;
        self.keep(&mut integration, &[]).await;
        self.tell_goal(&integration, TeamActivityWhat::Landed { into: work })
            .await;
        Ok(integration)
    }

    /// The goal's title, for the merge commit.
    async fn goal_title(&self, goal: &str) -> String {
        let id = goal.to_owned();
        self.store
            .call(move |store| store.team_goal(&id))
            .await
            .ok()
            .flatten()
            .map(|goal| goal.title)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_lists_files_one_a_line_and_says_how_many_there_were() {
        let all = Listed {
            files: vec!["a.rs".into(), "b.rs".into()],
            total: 2,
        };
        let error = with_files(refused("dirty", "x"), &all);
        assert_eq!(error.param("files"), Some("a.rs\nb.rs"));
        assert_eq!(error.param("count"), None);
        let some = Listed {
            files: vec!["a.rs".into()],
            total: 70,
        };
        let error = with_files(refused("conflict", "x"), &some);
        assert_eq!(error.param("files"), Some("a.rs"));
        assert_eq!(error.param("count"), Some("70"));
    }
}
