//! `team.delete`: forgets tasks for good — their records, reports, transcripts, waiting
//! messages and images. Work is never dropped on the side: a running task is cancelled only
//! when asked, and its worktree and branch go only when asked, by `team.clean`'s rules.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    DeleteTeamJobs, Event, MAX_DELETED_JOBS, Removed, TeamDeleteReason, TeamDeleteRefusal,
    TeamDeleted, TeamJobState, TeamWorkLoss,
};
use tokio::time::Instant;

use super::Team;
use super::board::Wish;
use super::clean::Unclean;
use super::jobs::Refusal;
use super::report;

/// How long a cancelled run may take to stop before the deletion gives up.
const STOP_WAIT: Duration = Duration::from_secs(25);

impl Team {
    pub(crate) async fn delete(
        self: &Arc<Self>,
        params: DeleteTeamJobs,
    ) -> Result<TeamDeleted, String> {
        if params.jobs.len() > MAX_DELETED_JOBS {
            return Err(format!("delete at most {MAX_DELETED_JOBS} tasks at once"));
        }
        let mut ids = params.jobs;
        let mut seen = std::collections::HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        let mut answer = TeamDeleted {
            deleted: Vec::new(),
            refused: Vec::new(),
        };
        for id in ids {
            match self
                .delete_one(&id, params.cancel, params.clean, params.force)
                .await
            {
                Ok(()) => answer.deleted.push(id),
                Err((reason, message)) => answer.refused.push(TeamDeleteRefusal {
                    job: super::stream::clean(&id, 40),
                    reason: reason.reason,
                    loss: reason.loss,
                    message: super::stream::clean(&message, 300),
                }),
            }
        }
        Ok(answer)
    }

    async fn delete_one(
        self: &Arc<Self>,
        id: &str,
        cancel: bool,
        clean: bool,
        force: bool,
    ) -> Result<(), (Why, String)> {
        let not_found = || {
            (
                Why::from(TeamDeleteReason::NotFound),
                "there is no such task".to_owned(),
            )
        };
        let (state, is_running, is_cancelling) = {
            let board = self.board();
            let entry = board.get(id).ok_or_else(not_found)?;
            let is_cancelling = entry
                .wish
                .as_ref()
                .is_some_and(|wish| *wish.borrow() == Wish::Cancel);
            (entry.job.state, entry.wish.is_some(), is_cancelling)
        };
        if is_running {
            if is_cancelling || state == TeamJobState::Cancelled {
                if !cancel {
                    return Err(stopping());
                }
            } else if !cancel {
                return Err((
                    Why::from(TeamDeleteReason::Running),
                    "the task is running; cancel it before deleting it".into(),
                ));
            } else {
                self.cancel(id, cm_proto::TeamSpeaker::User).await.map_err(
                    |refusal| match refusal {
                        Refusal::Unknown => not_found(),
                        Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => {
                            (Why::from(TeamDeleteReason::Running), reason)
                        }
                    },
                )?;
            }
            if !self.stopped(id).await {
                return Err(stopping());
            }
        }
        if clean {
            self.clean_checked(id, true, force)
                .await
                .map_err(|unclean| match unclean {
                    Unclean::NeedsForce(loss, reason) => (
                        Why {
                            reason: TeamDeleteReason::NeedsForce,
                            loss: Some(loss),
                        },
                        reason,
                    ),
                    Unclean::Refused(Refusal::Unknown) => not_found(),
                    Unclean::Refused(
                        Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. },
                    ) => (Why::from(TeamDeleteReason::CleanFailed), reason),
                })?;
        }
        // Checked again with the removal: a resume may have started a run meanwhile.
        let (entry, resolved) = {
            let mut board = self.board();
            match board.get(id) {
                None => return Err(not_found()),
                Some(entry) if entry.wish.is_some() => {
                    return Err((
                        Why::from(TeamDeleteReason::Running),
                        "the task started running again".into(),
                    ));
                }
                Some(_) => {
                    let entry = board.remove(id).ok_or_else(not_found)?;
                    let resolved = board.forget_dependency(&entry);
                    (entry, resolved)
                }
            }
        };
        self.dependencies_resolved(&resolved).await;
        self.forget_handoff(id);
        let folder = report::task_folder(&self.instances, &entry.job);
        let job = id.to_owned();
        if let Err(error) = self
            .store
            .call(move |store| store.delete_team_job(&job))
            .await
        {
            tracing::warn!(job = id, code = %error.code, "could not delete a stored task");
        }
        self.live.held.forget(id);
        {
            // No write of the transcript can land after its file is gone.
            let _writing = self.live.writing.lock().await;
            self.forget_logs(&[id.to_owned()]);
            let job = id.to_owned();
            let _ = tokio::task::spawn_blocking(move || {
                report::remove(&folder, &job);
                Self::drop_transcript(&folder, &job);
            })
            .await;
        }
        if let Some(team) = super::roles::place::team_of(&entry.job) {
            // Off the suggestion cards it waited on.
            self.settle_task(team, id).await;
        }
        tracing::info!(job = id, cleaned = clean, "deleted a task");
        self.events
            .publish(Event::TeamJobRemoved(Removed { id: id.to_owned() }));
        self.changes
            .send_modify(|changes| *changes = changes.wrapping_add(1));
        self.publish_notifications().await;
        Ok(())
    }

    /// Waits for the run that owns the task to end.
    async fn stopped(&self, id: &str) -> bool {
        let mut changes = self.changes.subscribe();
        let deadline = Instant::now() + STOP_WAIT;
        loop {
            changes.borrow_and_update();
            let is_running = self
                .board()
                .get(id)
                .is_some_and(|entry| entry.wish.is_some());
            if !is_running {
                return true;
            }
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return false },
                () = tokio::time::sleep_until(deadline) => return false,
            }
        }
    }
}

/// Why a task was not deleted.
struct Why {
    reason: TeamDeleteReason,
    loss: Option<TeamWorkLoss>,
}

impl From<TeamDeleteReason> for Why {
    fn from(reason: TeamDeleteReason) -> Self {
        Self { reason, loss: None }
    }
}

fn stopping() -> (Why, String) {
    (
        Why::from(TeamDeleteReason::Stopping),
        "the task was cancelled and is still stopping; try again in a moment".into(),
    )
}
