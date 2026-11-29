//! Tasks across the daemon's life: what the last daemon left running, pausing everything
//! when this one stops, and forgetting a deleted account's tasks.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_model::{InstanceId, Language};
use cm_proto::{
    TeamAttempt, TeamAttemptCause, TeamHistoryEntry, TeamJobState, TeamSpeaker, TeamVerdict,
};

use super::Team;
use super::board::{self, Entry, Wish};
use super::note::Note;
use super::orders::attempts::{self, RunEnd};
use super::report;

/// How long stopping waits for running tasks to pause and be stored.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(15);

impl Team {
    /// Reads the stored tasks when the daemon starts. Tasks that were running when the last
    /// daemon ended without pausing them are paused now, or failed if they never started.
    pub(crate) async fn recover(self: &Arc<Self>) {
        let records = match self.store.call(|store| store.list_team_jobs()).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the stored tasks");
                return;
            }
        };
        let mut stopped = Vec::new();
        let mut lost = Vec::new();
        {
            let mut board = self.board();
            for record in records {
                let mut entry = Entry::from_record(record);
                // Still running when the last daemon ended without pausing it: a crash.
                if board::is_active(entry.job.state) {
                    lost.push((entry.job.id.clone(), lost_run(&entry)));
                }
                // Stopped when the last daemon stopped, rather than by the person.
                let was_stopped = matches!(
                    (entry.job.state, &entry.note),
                    (TeamJobState::Paused, Some(Note::StoppedWhileRunning))
                        | (TeamJobState::Failed, Some(Note::StoppedBeforeStart))
                );
                if board::is_active(entry.job.state) || was_stopped {
                    // It waits for its worker again and goes on by itself: in its own
                    // conversation when it has one, else from the start.
                    entry.job.state = TeamJobState::Queued;
                    entry.note = Some(Note::Requeued);
                    entry.wish = None;
                    if !entry.can_continue()
                        && entry.order.base_ref.is_none()
                        && !entry.base.is_empty()
                    {
                        entry.order.base_ref = Some(entry.base.clone());
                    }
                    // The run ended with the last daemon, at the latest when it last changed.
                    entry.job.run_ended_at.get_or_insert(entry.job.updated_at);
                    stopped.push(entry.job.id.clone());
                }
                board.insert(entry);
            }
        }
        // Files a team's task kept in its main account's folder, before teams kept their own.
        let team_jobs: Vec<cm_proto::TeamJob> = self
            .board()
            .entries()
            .map(|entry| entry.job.clone())
            .filter(super::roles::place::is_team_owned)
            .collect();
        if !team_jobs.is_empty() {
            let instances = self.instances.clone();
            let _ = tokio::task::spawn_blocking(move || {
                for job in &team_jobs {
                    report::move_to_team(&instances, job);
                }
            })
            .await;
        }
        for (id, mut attempt) in lost {
            let entries = self
                .history(&id)
                .await
                .map(|history| history.entries)
                .unwrap_or_default();
            (attempt.cause, attempt.answers, attempt.by) = lost_cause(&entries);
            self.add_history(&id, TeamHistoryEntry::Attempt(Box::new(attempt)))
                .await;
        }
        for id in &stopped {
            self.save(id).await;
            // It goes on by itself: "paused when Claude Manager stopped" is no news.
            self.learned(id).await;
        }
        self.restore_questions().await;
        // Before the scheduler's first pass: where a task went (pinned, borrowed) decides who
        // may take it, and its merge, review and escalation (phase 2) whether it may start.
        self.recall_dispatch().await;
        // Merges the last daemon left under way wait in their queues again (part A2).
        self.recover_integrations().await;
        self.recall_links().await;
        self.follow_integrations();
        if !stopped.is_empty() {
            tracing::info!(
                count = stopped.len(),
                "queued again the tasks that were running when Claude Manager last ended"
            );
        }
    }

    /// Pauses every running task and waits a moment for them to be stored.
    pub(crate) async fn shutdown(&self) {
        self.is_closing.store(true, Ordering::Release);
        self.integration.stop();
        self.kick();
        for entry in self.board().entries() {
            if let Some(wish) = &entry.wish {
                wish.send_replace(Wish::Shutdown);
            }
        }
        self.runs.close();
        if tokio::time::timeout(SHUTDOWN_GRACE, self.runs.wait())
            .await
            .is_err()
        {
            tracing::warn!("some tasks did not pause in time");
        }
    }

    /// Forgets the tasks of a deleted account, ending those that run. Its rows are gone with
    /// it already; reports kept for other main accounts go too. A team's tasks are the team's:
    /// those the account worked on go to the next member of their role, as when a member
    /// leaves it (running ones once their run ends).
    pub(crate) async fn forget_account(&self, account: InstanceId) {
        self.forget_quota(account);
        self.hand_over_from(account);
        let (removed, resolved) = {
            let mut board = self.board();
            let ids = board.ids(|job| {
                !super::roles::place::is_team_owned(job)
                    && (job.leader == account || job.helper == Some(account))
            });
            let removed: Vec<Entry> = ids.iter().filter_map(|id| board.remove(id)).collect();
            let resolved: Vec<String> = removed
                .iter()
                .flat_map(|gone| board.forget_dependency(gone))
                .collect();
            (removed, resolved)
        };
        self.dependencies_resolved(&resolved).await;
        let leaders: Vec<(std::path::PathBuf, String)> = removed
            .iter()
            .map(|entry| {
                (
                    report::task_folder(&self.instances, &entry.job),
                    entry.job.id.clone(),
                )
            })
            .collect();
        for entry in &removed {
            if let Some(wish) = &entry.wish {
                wish.send_replace(Wish::Cancel);
            }
        }
        let ids: Vec<String> = leaders.iter().map(|(_, id)| id.clone()).collect();
        self.forget_logs(&ids);
        let gone = ids.clone();
        let _ = self
            .store
            .call(move |store| {
                for id in &gone {
                    store.delete_team_job(id)?;
                }
                Ok(())
            })
            .await;
        let _ = tokio::task::spawn_blocking(move || {
            for (folder, id) in &leaders {
                report::remove(folder, id);
                Self::drop_transcript(folder, id);
            }
        })
        .await;
        self.changes
            .send_modify(|changes| *changes = changes.wrapping_add(1));
        self.publish_notifications().await;
    }
}

impl Team {
    /// A deleted account's tasks of a team leave it: a running one pauses to go to the next
    /// member when its run ends, the others go at the next scheduling pass.
    fn hand_over_from(&self, account: InstanceId) {
        let cause = cm_proto::TeamHandoverCause::MemberRemoved;
        let mut pausing = Vec::new();
        {
            let mut board = self.board();
            let ids = board.ids(|job| {
                super::roles::place::is_team_owned(job)
                    && job.helper == Some(account)
                    && !super::board::is_finished(job.state)
            });
            for id in ids {
                let Some(entry) = board.get_mut(&id) else {
                    continue;
                };
                match &entry.wish {
                    Some(wish) => {
                        wish.send_replace(Wish::Pause);
                        entry.handing_over = Some(cause);
                        // As any member that leaves while it runs: pausing at the end of
                        // its step, which the app shows, and no new task is counted on it.
                        if entry.job.state == cm_proto::TeamJobState::Working {
                            entry.job.state = cm_proto::TeamJobState::Pausing;
                            entry.job.updated_at = jiff::Timestamp::now();
                            pausing.push(self.view(entry));
                        }
                    }
                    None => {
                        entry.avoid = Some(super::scheduler::plan::WorkerKey::Account(account));
                        entry.avoid_cause = Some(cause);
                    }
                }
                tracing::info!(job = id, "a deleted account's task goes to another member");
            }
        }
        for job in pausing {
            self.publish(job);
        }
        self.kick();
    }
}

/// The run a crash ended, as its history keeps it: it ended at the task's last change.
fn lost_run(entry: &Entry) -> TeamAttempt {
    let (state, _) = interrupted(entry.can_continue());
    let ended_at = entry.job.updated_at;
    let worked = entry.job.run_started_at.map_or(Duration::ZERO, |started| {
        ended_at.duration_since(started).unsigned_abs()
    });
    let note = Note::Interrupted {
        reason: "Claude Manager stopped unexpectedly while it ran".into(),
    };
    attempts::attempt(
        entry,
        RunEnd {
            state,
            note: Some(note.text(Language::En)),
            note_kind: Some(note.kind()),
            report: None,
            outcome: None,
            now: ended_at,
            worked,
        },
    )
}

/// Why the lost run had started, from what came before it in the history (what started it
/// is not stored).
fn lost_cause(
    entries: &[TeamHistoryEntry],
) -> (TeamAttemptCause, Option<u32>, Option<TeamSpeaker>) {
    match entries.last() {
        None | Some(TeamHistoryEntry::Created(_) | TeamHistoryEntry::Reassigned(_)) => {
            (TeamAttemptCause::Task, None, None)
        }
        Some(TeamHistoryEntry::Review(review)) if review.verdict == TeamVerdict::SentBack => {
            (TeamAttemptCause::Fix, Some(review.round), None)
        }
        Some(TeamHistoryEntry::Retry(retry)) => (TeamAttemptCause::Retry, None, retry.by),
        Some(_) => (TeamAttemptCause::Continue, None, None),
    }
}

/// A task that was running when the daemon went away.
pub(super) fn interrupted(has_session: bool) -> (TeamJobState, Note) {
    if has_session {
        (TeamJobState::Paused, Note::StoppedWhileRunning)
    } else {
        (TeamJobState::Failed, Note::StoppedBeforeStart)
    }
}
