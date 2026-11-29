//! `teams.retryMerge` (`docs/team-dispatch.md`〈重試〉): the person tries a stopped or failed
//! merge again. Its open integration task is cancelled first; the item goes back to the queue
//! in its old place, with its integration tasks counted from none again.

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{ApiError, TeamJob, TeamMergeState, TeamSpeaker};

use super::super::Team;
use super::super::board;
use super::commands::Repo;

impl Team {
    pub(crate) async fn retry_merge(self: &Arc<Self>, id: &str) -> Result<TeamJob, ApiError> {
        let not_found = || ApiError::not_found("task", id);
        let not_retryable = || {
            ApiError::invalid_request("the task's merge has not stopped or failed")
                .with_param("reason", "not_retryable")
        };
        if self.board().get(id).is_none() {
            return Err(not_found());
        }
        let merging = self.merging(id).ok_or_else(not_retryable)?;
        let lock = self.integration.lock(&merging.key);
        let Ok(held) = Arc::clone(&lock).try_lock_owned() else {
            return Err(ApiError::invalid_request(
                "the integration branch is merging or checking; try again when it is done",
            )
            .with_param("reason", "busy"));
        };
        let mut integration = self
            .read_integration(&merging.key)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(not_retryable)?;
        let item = integration
            .items
            .iter()
            .find(|item| item.job == id)
            .cloned()
            .ok_or_else(not_retryable)?;
        if !matches!(
            item.state,
            TeamMergeState::Conflict | TeamMergeState::CheckFailed | TeamMergeState::Failed
        ) {
            return Err(not_retryable());
        }
        if let Some(handed) = &item.integration_job {
            let is_open = self
                .board()
                .get(handed)
                .is_some_and(|entry| !board::is_finished(entry.job.state));
            if is_open && let Err(refusal) = self.cancel(handed, TeamSpeaker::User).await {
                tracing::warn!(
                    job = handed,
                    ?refusal,
                    "could not cancel an integration task"
                );
            }
        }
        // The branch's commit now: what it was accepted at, unless that could not be read then.
        let commit = match self.open_git(&mut integration).await {
            Some(account) => {
                let path = PathBuf::from(&merging.key.repository);
                let repo = Repo {
                    git: self.goal_git(account, &merging.key.goal),
                    path: &path,
                };
                repo.branch_commit(&merging.branch).await.ok().flatten()
            }
            None => None,
        };
        if let Some(back) = integration.items.iter_mut().find(|item| item.job == id) {
            back.state = TeamMergeState::Queued;
            back.rounds = 0;
            back.integration_job = None;
            back.conflict_files.clear();
            back.merge_commit = None;
            back.note = None;
            back.at = jiff::Timestamp::now();
            if let Some(commit) = commit {
                back.commit = commit;
            }
        }
        if integration.state == cm_proto::TeamIntegrationState::Conflict
            && !integration
                .items
                .iter()
                .any(|item| item.state.is_blocking())
        {
            integration.state = cm_proto::TeamIntegrationState::Idle;
        }
        self.keep(&mut integration, &[id]).await;
        tracing::info!(job = id, "the person tries a task's merge again");
        drop(held);
        self.wake_integration(&merging.key);
        self.job(id).ok_or_else(not_found)
    }
}
