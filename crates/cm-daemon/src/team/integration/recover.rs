//! The merge queues across the daemon's life (`docs/team-dispatch.md`〈恢復〉, 〈佇列〉's
//! 喚醒): what the last daemon left merging or checking goes back to the queue (the branch only
//! ever moved by a compare and swap, so nothing is half done), and the queues are woken as
//! tasks finish, teams and folders change, and every five minutes while something waits.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::{Event, TeamIntegrationState, TeamJobState, TeamMergeState};
use tokio::sync::broadcast::error::RecvError;

use super::super::Team;
use super::super::board;
use super::Key;
use super::commands::Repo;
use crate::teams::integration::integration_view;

/// How often a queue that waits for something is looked at anyway.
const TICK: Duration = Duration::from_secs(5 * 60);

/// Which queues a wake reaches.
#[derive(Debug, Clone, Copy)]
enum Waking {
    /// Every one: as the daemon starts, or when events were missed.
    All,
    /// Those something outside them stops, and those at rest that may have work (a stopped,
    /// passed, failed or landed branch moves on its own events).
    Idle,
    /// Those something outside them stops (no git account, git failed).
    Stuck,
}

impl Team {
    /// After a restart: items the last daemon was merging or checking wait in the queue again
    /// (or, while an integration task resolves them, stay stopped), and their branches are idle.
    /// Before `recall_links` puts the items on the tasks.
    pub(in crate::team) async fn recover_integrations(&self) {
        let read = self
            .store
            .call(|store| {
                let mut read = Vec::new();
                for record in store.all_team_integrations()? {
                    let items = store.team_merge_items(&record.goal, &record.repository)?;
                    read.push((record, items));
                }
                Ok(read)
            })
            .await;
        let read = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the integration branches");
                return;
            }
        };
        for (record, items) in read {
            let Some(mut integration) = integration_view(record, items) else {
                continue;
            };
            let mut changed = Vec::new();
            for item in &mut integration.items {
                if matches!(
                    item.state,
                    TeamMergeState::Merging | TeamMergeState::Checking
                ) {
                    // A stopped item is never left merging any more; one an older daemon
                    // left so is stopped again as it was: a conflict names its files.
                    item.state = match (&item.integration_job, item.conflict_files.is_empty()) {
                        (None, _) => TeamMergeState::Queued,
                        (Some(_), false) => TeamMergeState::Conflict,
                        (Some(_), true) => TeamMergeState::CheckFailed,
                    };
                    item.at = jiff::Timestamp::now();
                    changed.push(item.job.clone());
                }
            }
            let was_busy = matches!(
                integration.state,
                TeamIntegrationState::Merging | TeamIntegrationState::Checking
            );
            if was_busy {
                integration.state = TeamIntegrationState::Idle;
            }
            if was_busy || !changed.is_empty() {
                tracing::info!(
                    goal = integration.goal,
                    "an integration branch goes on after a restart"
                );
                let changed: Vec<&str> = changed.iter().map(String::as_str).collect();
                self.keep(&mut integration, &changed).await;
            }
        }
    }

    /// Wakes the queues as what they wait for changes, until the daemon stops. Once.
    pub(in crate::team) fn follow_integrations(self: &Arc<Self>) {
        if self.integration.is_following.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let mut events = self.events.subscribe();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(TICK);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut states: HashMap<String, TeamJobState> = HashMap::new();
            let mut ticks = Waking::All;
            loop {
                let event = tokio::select! {
                    _ = tick.tick() => None,
                    received = events.recv() => Some(received),
                };
                let Some(team) = weak.upgrade() else {
                    return;
                };
                if team.is_closing() {
                    return;
                }
                match event {
                    None => {
                        team.wake_all(ticks).await;
                        ticks = Waking::Idle;
                    }
                    Some(Err(RecvError::Lagged(_))) => team.wake_all(Waking::All).await,
                    Some(Err(RecvError::Closed)) => return,
                    Some(Ok(Event::TeamJob(job))) => {
                        // A task of a goal finished, or an accepted one was sent back (its
                        // item leaves the queue): a merge, the final checks or a stopped item
                        // may go on. Its other changes do not matter here.
                        let was = states.insert(job.id.clone(), job.state);
                        let left_done = was == Some(TeamJobState::Done);
                        if was == Some(job.state) || !(board::is_finished(job.state) || left_done) {
                            continue;
                        }
                        if let Some(goal) = job.place.as_ref().and_then(|place| place.goal.clone())
                        {
                            team.wake_integration(&Key {
                                goal,
                                repository: job.folder.clone(),
                            });
                        }
                    }
                    Some(Ok(Event::TeamsChanged(_) | Event::FolderChanged(_))) => {
                        team.wake_all(Waking::Stuck).await;
                    }
                    Some(Ok(Event::TeamsGoal(goal))) if goal.is_archived => {
                        // Its own: it may wait for checks under way.
                        tokio::spawn(async move {
                            team.goal_archived(&goal.team, &goal.id).await;
                        });
                    }
                    Some(Ok(_)) => {}
                }
            }
        });
    }

    /// Wakes the queues `which` says.
    async fn wake_all(self: &Arc<Self>, which: Waking) {
        let read = self.store.call(|store| store.all_team_integrations()).await;
        let Ok(records) = read else {
            return;
        };
        for record in records {
            let is_waiting = match which {
                Waking::All => true,
                Waking::Idle => record.problem.is_some() || record.state == "idle",
                Waking::Stuck => record.problem.is_some(),
            };
            if !is_waiting {
                continue;
            }
            self.wake_integration(&Key {
                goal: record.goal,
                repository: record.repository,
            });
        }
    }

    /// The goal went to the archive: a branch that passed or landed gives up its checks
    /// worktrees, Linux's and this computer's (the branch stays). One still at work keeps them.
    async fn goal_archived(self: &Arc<Self>, team: &str, goal: &str) {
        let team = team.to_owned();
        let read = self
            .store
            .call(move |store| store.team_integrations(&team))
            .await;
        let Ok(records) = read else {
            return;
        };
        for record in records.into_iter().filter(|record| record.goal == goal) {
            let host = super::site::host_worktree(Path::new(&record.repository), &record.goal);
            let has_worktree =
                record.worktree.is_some() || tokio::fs::try_exists(&host).await.unwrap_or(false);
            if !has_worktree || !matches!(record.state.as_str(), "passed" | "landed") {
                continue;
            }
            let key = Key {
                goal: record.goal.clone(),
                repository: record.repository.clone(),
            };
            let lock = self.integration.lock(&key);
            let _held = lock.lock().await;
            let Ok(Some(mut integration)) = self.read_integration(&key).await else {
                continue;
            };
            let Some(account) = self.open_git(&mut integration).await else {
                continue;
            };
            let path = PathBuf::from(&key.repository);
            let repo = Repo {
                git: self.goal_git(account, &key.goal),
                path: &path,
            };
            if self.remove_goal_worktrees(&mut integration, &repo).await {
                self.keep(&mut integration, &[]).await;
            }
        }
    }
}
