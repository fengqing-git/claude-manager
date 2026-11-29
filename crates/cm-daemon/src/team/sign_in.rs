//! Accounts' Claude Code sign-ins as collaboration needs them (`docs/delegation.md`
//! 〈帳號暫不接單〉): a run that failed for its sign-in has the account read again at once, and a
//! sign-in that ends or comes back wakes the scheduler and tells the app, so tasks wait while
//! it is ended and start by themselves once someone signs in again. Tasks whose run failed for
//! the sign-in go on by themselves then too, as often as other automatic tries may.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};

use cm_model::InstanceId;
use cm_proto::{Event, TeamJobState};
use tokio::sync::broadcast::error::RecvError;

use super::Team;
use super::finish::worker_key;
use super::note::Note;
use super::scheduler::plan::WorkerKey;

/// How long after its run failed for the sign-in a task still goes on by itself once someone
/// signs in again; an older one waits for 再試一次.
const RESUME_WITHIN: jiff::SignedDuration = jiff::SignedDuration::from_hours(72);

impl Team {
    /// Follows the accounts' status until the daemon stops.
    pub(crate) fn follow_sign_ins(self: &Arc<Self>) {
        let mut events = self.events.subscribe();
        let team = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut ended: HashSet<InstanceId> = HashSet::new();
            // Whether each account's Claude Code could work, as last heard.
            let mut usable: HashMap<InstanceId, bool> = HashMap::new();
            loop {
                let event = events.recv().await;
                let Some(team) = team.upgrade() else {
                    return;
                };
                if team.is_closing() {
                    return;
                }
                match event {
                    Ok(Event::InstanceStatus(change)) => {
                        let is_ended = change.status.sign_in_ended;
                        let is_change = if is_ended {
                            ended.insert(change.instance)
                        } else {
                            ended.remove(&change.instance)
                        };
                        if is_change {
                            team.sign_in_changed(change.instance, is_ended).await;
                        }
                        let is_usable = change.status.signed_in_as.is_some() && !is_ended;
                        let was = usable.insert(change.instance, is_usable);
                        // Signed in after a sign-out that was seen, not just heard of at start.
                        if is_usable && was == Some(false) {
                            team.signed_in_again(change.instance).await;
                        }
                    }
                    Ok(Event::InstanceRemoved(removed)) => {
                        ended.remove(&removed.id);
                        usable.remove(&removed.id);
                    }
                    Ok(_) => {}
                    // A change may have been missed: the next pass and the app look again.
                    Err(RecvError::Lagged(_)) => {
                        team.kick();
                        team.publish_rests().await;
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }

    /// `account`'s sign-in ended, or someone signed in again: its tasks wait, or may start.
    pub(in crate::team) async fn sign_in_changed(&self, account: InstanceId, is_ended: bool) {
        tracing::info!(%account, is_ended, "a collaborator's Claude Code sign-in changed");
        if !is_ended {
            // Its starts failed for the sign-in; they need not hold it back any longer, nor
            // keep it off the tasks of a team it failed on.
            self.rests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .forgive_failures(&WorkerKey::Account(account));
            self.forgive_member(&WorkerKey::Account(account)).await;
        }
        self.kick();
        self.publish_rests().await;
    }

    /// Someone signed `account`'s Claude Code in again: its tasks whose last run failed for the
    /// sign-in, not long ago, go on in their conversations. Each counts as one of the task's
    /// automatic tries, so a sign-in that keeps ending cannot keep them running.
    pub(in crate::team) async fn signed_in_again(self: &Arc<Self>, account: InstanceId) {
        // Its starts failed for the sign-in: they need not hold it back.
        self.rests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forgive_failures(&WorkerKey::Account(account));
        self.forgive_member(&WorkerKey::Account(account)).await;
        let since = jiff::Timestamp::now() - RESUME_WITHIN;
        let ids = self.board().ids(|job| {
            job.state == TeamJobState::Failed
                && job.helper == Some(account)
                && job.run_ended_at.is_some_and(|ended| ended >= since)
        });
        for id in ids {
            let is_signed_out = self.board().get(&id).is_some_and(|entry| {
                worker_key(entry) == Some(WorkerKey::Account(account))
                    && matches!(entry.note, Some(Note::SignedOut { .. }))
            });
            if !is_signed_out {
                continue;
            }
            match self.retry_by(&id, None).await {
                Ok(_) => tracing::info!(job = id, %account, "signed in again: a task goes on"),
                Err(refusal) => {
                    tracing::info!(job = id, %account, ?refusal, "signed in again, but a task stays as it was");
                }
            }
        }
    }

    /// A run of `worker` ended with `note`: one that failed for its account's sign-in has the
    /// account read again at once, so that its status says so before long.
    pub(in crate::team) fn recheck_sign_in(&self, worker: Option<&WorkerKey>, note: Option<&Note>) {
        if let (Some(WorkerKey::Account(account)), Some(Note::SignedOut { .. })) = (worker, note) {
            tracing::info!(%account, "a run failed for its sign-in; reading the sign-in again");
            self.linux.recheck_sign_in(*account);
        }
    }
}
