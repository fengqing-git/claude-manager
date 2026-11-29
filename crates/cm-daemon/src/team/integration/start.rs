//! Making a goal's integration branch, and where the goal's tasks start
//! (`docs/team-dispatch.md`〈建立與任務的起點〉): from the work branch's commit when the goal's
//! first task starts or is accepted; each new task of the goal then starts from the branch's
//! commit at that moment, with the work branch's new commits brought in first.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{TeamIntegration, TeamIntegrationProblem, TeamIntegrationState, integration_branch};
use jiff::Timestamp;

use super::super::Team;
use super::commands::Repo;
use super::{Key, Merging, record};

/// What a new task starts from when nothing says otherwise.
const DEFAULT_BASE: &str = "HEAD";

impl Team {
    /// What task `id` starts from: `requested`, unless that is only the default (`HEAD`) and
    /// the task is a goal's, which starts from its goal's integration branch.
    pub(in crate::team) async fn start_from(self: &Arc<Self>, id: &str, requested: &str) -> String {
        if requested != DEFAULT_BASE {
            return requested.to_owned();
        }
        self.goal_base(id)
            .await
            .unwrap_or_else(|| requested.to_owned())
    }

    /// Where task `id` starts when it starts for the first time without a base of its own: its
    /// goal's integration branch, made now if need be, with the work branch's new commits in.
    /// `None` for a task of no goal, or when the branch cannot be had (it starts from the
    /// folder's `HEAD` then, as before).
    pub(in crate::team) async fn goal_base(self: &Arc<Self>, id: &str) -> Option<String> {
        let merging = self.merging(id)?;
        // New tasks keep the default (`HEAD`) as theirs until they start.
        let has_base = self.board().get(id).is_none_or(|entry| {
            entry
                .order
                .base_ref
                .as_deref()
                .is_some_and(|base| base != DEFAULT_BASE)
        });
        if merging.integrates.is_some() || has_base {
            return None;
        }
        let team = Arc::clone(self);
        let id = id.to_owned();
        // On its own: a run stopped meanwhile never cuts a sync short.
        tokio::spawn(async move { team.start_point(&merging, &id).await })
            .await
            .ok()
            .flatten()
    }

    async fn start_point(self: &Arc<Self>, merging: &Merging, id: &str) -> Option<String> {
        let lock = self.integration.lock(&merging.key);
        let _held = match Arc::clone(&lock).try_lock_owned() {
            Ok(held) => held,
            Err(_) => {
                // A merge or its checks run: the branch as it is now is a fine start.
                if let Ok(Some(found)) = self.read_integration(&merging.key).await
                    && found.head.is_some()
                {
                    return found.head;
                }
                lock.lock_owned().await
            }
        };
        let mut integration = self
            .ensure(&merging.key, &merging.team, Some(id))
            .await
            .inspect_err(|problem| {
                tracing::warn!(
                    job = id,
                    problem,
                    "a task starts without its goal's integration branch"
                );
            })
            .ok()?;
        let account = self.open_git(&mut integration).await?;
        let path = PathBuf::from(&merging.key.repository);
        let repo = Repo {
            git: self.goal_git(account, &merging.key.goal),
            path: &path,
        };
        if !self.read_head(&mut integration, &repo).await {
            return None;
        }
        self.sync(&mut integration, &repo, Some(id)).await;
        integration.head
    }

    /// The integration branch of `key`, made now from the folder's work branch when it does not
    /// exist yet; why not when it cannot be.
    pub(super) async fn ensure(
        self: &Arc<Self>,
        key: &Key,
        team: &str,
        about: Option<&str>,
    ) -> Result<TeamIntegration, String> {
        if let Some(found) = self.read_integration(key).await? {
            return Ok(found);
        }
        let account = self
            .goal_git_account(team, &key.goal, Path::new(&key.repository))
            .await
            .ok_or("no account of the team can change the repository's folder")?;
        self.linux.prepare(account).await?;
        let path = PathBuf::from(&key.repository);
        let repo = Repo {
            git: self.goal_git(account, &key.goal),
            path: &path,
        };
        let work = repo.current_branch().await?;
        let base = match &work {
            Some(work) => repo.branch_commit(work).await?,
            None => repo.commit_of("HEAD").await?,
        }
        .ok_or("the folder has no commit yet")?;
        let branch = integration_branch(&key.goal);
        let (head, problem, note) = match repo.create_branch(&branch, &base).await {
            Ok(true) => (Some(base.clone()), None, None),
            // Made by a daemon that stopped before it kept the branch: taken up as it is.
            Ok(false) => (repo.branch_commit(&branch).await?, None, None),
            Err(problem) => (
                None,
                Some(TeamIntegrationProblem::GitFailed),
                Some(record::note(&problem)),
            ),
        };
        let now = Timestamp::now();
        let mut integration = TeamIntegration {
            team: team.to_owned(),
            goal: key.goal.clone(),
            repository: key.repository.clone(),
            branch,
            base: base.clone(),
            head,
            synced: work.as_ref().map(|_| base),
            work_branch: work,
            worktree: None,
            state: TeamIntegrationState::Idle,
            problem,
            note,
            items: Vec::new(),
            last_check: None,
            final_rounds: 0,
            landed: None,
            created_at: now,
            updated_at: now,
        };
        if !self.keep(&mut integration, &[]).await {
            return Err("Claude Manager could not keep the goal's integration branch".into());
        }
        tracing::info!(
            goal = key.goal,
            job = about,
            "made a goal's integration branch"
        );
        Ok(integration)
    }

    /// The account that runs git for `integration` now, its Linux up; the branch says why when
    /// there is none.
    pub(super) async fn open_git(&self, integration: &mut TeamIntegration) -> Option<InstanceId> {
        let found = self
            .goal_git_account(
                &integration.team,
                &integration.goal,
                Path::new(&integration.repository),
            )
            .await;
        let problem = match found {
            None => Some((TeamIntegrationProblem::NoGitAccount, None)),
            Some(account) => match self.linux.prepare(account).await {
                Ok(()) => None,
                Err(problem) => Some((
                    TeamIntegrationProblem::GitFailed,
                    Some(record::note(&format!(
                        "the git account's sandbox did not start: {problem}"
                    ))),
                )),
            },
        };
        match problem {
            None => {
                if integration.problem == Some(TeamIntegrationProblem::NoGitAccount) {
                    integration.problem = None;
                    integration.note = None;
                    self.keep(integration, &[]).await;
                }
                found
            }
            Some((problem, note)) => {
                self.set_problem(integration, problem, note).await;
                None
            }
        }
    }

    /// Says why the branch cannot go on by itself; kept and told when that changed.
    pub(super) async fn set_problem(
        &self,
        integration: &mut TeamIntegration,
        problem: TeamIntegrationProblem,
        note: Option<String>,
    ) {
        if integration.problem != Some(problem) || integration.note != note {
            tracing::info!(
                goal = integration.goal,
                ?problem,
                "an integration branch waits"
            );
            integration.problem = Some(problem);
            integration.note = note;
            self.keep(integration, &[]).await;
        }
    }

    /// Clears `problem` once what it said is over.
    pub(super) async fn clear_problem(
        &self,
        integration: &mut TeamIntegration,
        problem: TeamIntegrationProblem,
    ) {
        if integration.problem == Some(problem) {
            integration.problem = None;
            integration.note = None;
            self.keep(integration, &[]).await;
        }
    }

    /// Reads where the branch is now (`head`); one that is gone is made again where it was.
    /// False when git could not say.
    pub(super) async fn read_head(
        &self,
        integration: &mut TeamIntegration,
        repo: &Repo<'_>,
    ) -> bool {
        let read = match repo.branch_commit(&integration.branch).await {
            Ok(Some(head)) => Ok(head),
            Ok(None) => {
                let at = integration
                    .head
                    .clone()
                    .unwrap_or_else(|| integration.base.clone());
                match repo.create_branch(&integration.branch, &at).await {
                    Ok(_) => repo
                        .branch_commit(&integration.branch)
                        .await
                        .and_then(|head| head.ok_or_else(|| "the branch could not be made".into())),
                    Err(problem) => Err(problem),
                }
            }
            Err(problem) => Err(problem),
        };
        match read {
            Ok(head) => {
                if integration.head.as_deref() != Some(head.as_str()) {
                    integration.head = Some(head);
                    self.keep(integration, &[]).await;
                }
                self.clear_problem(integration, TeamIntegrationProblem::GitFailed)
                    .await;
                true
            }
            Err(problem) => {
                self.set_problem(
                    integration,
                    TeamIntegrationProblem::GitFailed,
                    Some(record::note(&problem)),
                )
                .await;
                false
            }
        }
    }
}
