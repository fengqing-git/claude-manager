//! Each goal's integration branch and merge queue (`docs/team-dispatch.md`〈整合分支與合併佇列〉,
//! part A2 of phase 2): accepted tasks merged one at a time into `cm/goal/<goal>` with
//! `git merge-tree`, conflicts and failed merge checks handed out as integration tasks, the
//! final checks, and landing (`teams.landGoal`). The branch only ever moves by a compare and
//! swap of its ref, so no working folder is touched and nothing is left half merged.

mod commands;
mod finals;
mod handout;
mod land;
mod news;
mod queue;
mod record;
mod recover;
mod retry;
mod site;
mod start;
mod sync;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use cm_proto::{TeamIntegrates, TeamMergeItem, TeamMergeState};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use self::commands::Repo;
pub(in crate::team) use self::site::Side;
use super::Team;
use super::git::Git;

/// One integration branch: a goal's, in one repository (a path on this computer).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) goal: String,
    pub(super) repository: String,
}

impl Key {
    fn of(integration: &cm_proto::TeamIntegration) -> Self {
        Self {
            goal: integration.goal.clone(),
            repository: integration.repository.clone(),
        }
    }
}

/// What the merge queues hold while the daemon runs: one lock per integration branch, which
/// syncing, merging, checking, landing, retrying and recovery all take, and the passes that
/// run or are asked for.
#[derive(Debug, Default)]
pub(in crate::team) struct Integrations {
    locks: Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>,
    /// The branches a pass runs for; true when another is asked for meanwhile.
    passes: Mutex<HashMap<Key, bool>>,
    /// The work branch commit 監工 last heard conflicts, by branch.
    sync_told: Mutex<HashMap<Key, String>>,
    /// Ends the checks that run when the daemon stops.
    stop: CancellationToken,
    is_following: AtomicBool,
    /// The goals' acceptance matrices: who set them how often, and what 監工 heard.
    pub(in crate::team) matrices: super::matrix::Matrices,
    /// What the project's checks say in tests, in turn, instead of running them.
    #[cfg(test)]
    stand_in: Mutex<std::collections::VecDeque<Vec<cm_proto::TeamCheckResult>>>,
    /// In tests, while set, checks wait for a permit of it before they say anything.
    #[cfg(all(test, unix))]
    gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// In tests, while set, the tasks handed out: put on the board as part B2 would.
    #[cfg(all(test, unix))]
    handed: Mutex<Option<Vec<super::spawn::SpawnAsk>>>,
}

impl Integrations {
    fn lock(&self, key: &Key) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(key.clone()).or_default())
    }

    fn passes(&self) -> MutexGuard<'_, HashMap<Key, bool>> {
        self.passes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether 監工 should hear that `commit` of the work branch conflicts: once per commit.
    /// After a restart, a conflict the branch already says (`was_said`) counts as heard.
    fn sync_told(&self, key: &Key, commit: &str, was_said: bool) -> bool {
        let mut told = self
            .sync_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let is_new = match told.get(key) {
            Some(last) => last != commit,
            None => !was_said,
        };
        told.insert(key.clone(), commit.to_owned());
        is_new
    }

    /// The daemon stops: checks under way end.
    pub(in crate::team) fn stop(&self) {
        self.stop.cancel();
    }

    /// What the next checks say, in tests.
    #[cfg(all(test, unix))]
    pub(super) fn stand_in(&self, results: Vec<cm_proto::TeamCheckResult>) {
        self.stand_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(results);
    }

    /// What the test said these checks find, if it said anything.
    #[cfg(test)]
    pub(in crate::team) fn stood_in(&self) -> Option<Vec<cm_proto::TeamCheckResult>> {
        self.stand_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}

/// A task the queue may take: accepted in a goal, of a team, with a branch.
struct Merging {
    key: Key,
    team: String,
    branch: String,
    title: String,
    integrates: Option<TeamIntegrates>,
    /// The commit its worktree started from.
    base: String,
}

impl Team {
    /// A task was just accepted, by anyone (監工, the person, Claude Manager). Queues its accepted
    /// commit in its goal's integration branch, or, for an integration task
    /// (`place.integrates`), lets the queue fast-forward the branch to it. Nothing for a task
    /// without a goal, a review task (`place.reviews`) or an old task. Part B2 calls it after
    /// every `accept` that succeeded; it returns at once (the queue works on its own).
    pub(in crate::team) async fn enqueue_merge(self: &Arc<Self>, id: &str) {
        let Some(merging) = self.merging(id) else {
            return;
        };
        if merging.integrates.is_none() {
            self.hold_until_queued(id);
        }
        let team = Arc::clone(self);
        let id = id.to_owned();
        tokio::spawn(async move {
            match merging.integrates.clone() {
                Some(integrates) => team.relink(&merging, &id, &integrates).await,
                None => team.queue_task(&merging, &id).await,
            }
            team.wake_integration(&merging.key);
        });
    }

    /// Task `id` shows a queued merge at once, before git is asked anything: tasks that depend
    /// on it, or that touch its folders, wait from the moment it is accepted, not from when its
    /// item is kept. An item still waiting stays as it is; a merged one (accepted again after it
    /// was sent back) waits again.
    fn hold_until_queued(&self, id: &str) {
        let held = {
            let board = self.board();
            let Some(entry) = board.get(id) else {
                return;
            };
            let shown = entry
                .job
                .place
                .as_ref()
                .and_then(|place| place.flow.merge.clone());
            if shown
                .as_ref()
                .is_some_and(|item| item.state != TeamMergeState::Merged)
            {
                return;
            }
            let now = Timestamp::now();
            TeamMergeItem {
                job: id.to_owned(),
                state: TeamMergeState::Queued,
                commit: shown.map_or_else(|| entry.base.clone(), |item| item.commit),
                queued_at: now,
                at: now,
                conflict_files: Vec::new(),
                integration_job: None,
                rounds: 0,
                merge_commit: None,
                note: None,
            }
        };
        self.show_item(id, Some(held));
    }

    /// Queues task `id` as [`Team::enqueue_merge`] does. Tests of the `fake` build only.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn queue_merge(self: &Arc<Self>, id: &str) {
        self.enqueue_merge(id).await;
    }

    /// What the queue needs of task `id`, when it is one it takes.
    fn merging(&self, id: &str) -> Option<Merging> {
        let board = self.board();
        let entry = board.get(id)?;
        let place = entry.job.place.as_ref().filter(|place| !place.is_legacy)?;
        // Only names Claude Manager made reach git: `cm/<member>/<task>` and a goal's id.
        let branch = &entry.job.branch;
        let is_ours =
            super::naming::slug_of(branch).is_some() && super::limits::base(branch).is_ok();
        let goal = place
            .goal
            .clone()
            .filter(|goal| cm_proto::is_goal_id(goal))?;
        if place.flow.reviews.is_some() || !is_ours {
            return None;
        }
        Some(Merging {
            key: Key {
                goal,
                repository: entry.job.folder.clone(),
            },
            team: place.team.clone(),
            branch: entry.job.branch.clone(),
            title: entry.job.title.clone(),
            integrates: place.flow.integrates.clone(),
            base: entry.base.clone(),
        })
    }

    /// Queues task `id`'s branch as it is now: a new item, or one accepted again with other
    /// work; the same commit again changes nothing.
    async fn queue_task(self: &Arc<Self>, merging: &Merging, id: &str) {
        let lock = self.integration.lock(&merging.key);
        let _held = lock.lock().await;
        let mut integration = match self.ensure(&merging.key, &merging.team, Some(id)).await {
            Ok(integration) => integration,
            Err(problem) => {
                tracing::warn!(job = id, problem, "could not queue a task's merge");
                self.show_kept_item(id).await;
                self.tell_lead(Some(id), &news::not_queued(&merging.title, &problem))
                    .await;
                return;
            }
        };
        let read = match self.open_git(&mut integration).await {
            Some(account) => {
                let path = PathBuf::from(&merging.key.repository);
                let repo = Repo {
                    git: self.goal_git(account, &merging.key.goal),
                    path: &path,
                };
                repo.branch_commit(&merging.branch).await
            }
            None => Err("no account can run git for the goal".to_owned()),
        };
        let now = Timestamp::now();
        let (commit, note) = match read {
            Ok(Some(commit)) => (commit, None),
            Ok(None) | Err(_) if commands::is_commit(&merging.base) => (
                merging.base.clone(),
                Some(record::note(&format!(
                    "Claude Manager could not read the branch {}",
                    merging.branch
                ))),
            ),
            _ => {
                tracing::warn!(job = id, "a task's branch could not be read to queue it");
                self.show_kept_item(id).await;
                self.tell_lead(
                    Some(id),
                    &news::not_queued(&merging.title, "its branch could not be read"),
                )
                .await;
                return;
            }
        };
        let item = integration.items.iter_mut().find(|item| item.job == id);
        let fresh = || TeamMergeItem {
            job: id.to_owned(),
            state: TeamMergeState::Queued,
            commit: commit.clone(),
            queued_at: now,
            at: now,
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        };
        match item {
            // The same work again: it stands as it was.
            Some(item) if item.commit == commit && note.is_none() => {
                let kept = item.clone();
                self.show_item(id, Some(kept));
                return;
            }
            Some(item) => *item = fresh(),
            None => integration.items.push(fresh()),
        }
        if let Some(note) = note
            && let Some(item) = integration.items.iter_mut().find(|item| item.job == id)
        {
            item.state = TeamMergeState::Failed;
            item.note = Some(note);
        }
        tracing::info!(
            job = id,
            goal = merging.key.goal,
            "a task waits to be merged"
        );
        self.keep(&mut integration, &[id]).await;
    }

    /// An integration task was accepted: it resolves the item it was made for, even after a
    /// try of it failed and 監工 tried it again.
    async fn relink(&self, merging: &Merging, id: &str, integrates: &TeamIntegrates) {
        let lock = self.integration.lock(&merging.key);
        let _held = lock.lock().await;
        let Ok(Some(mut integration)) = self.read_integration(&merging.key).await else {
            return;
        };
        let Some(item) = integration
            .items
            .iter_mut()
            .find(|item| item.job == integrates.job)
        else {
            return;
        };
        if !item.state.is_blocking()
            || integrates.round != item.rounds
            || item.integration_job.as_deref() == Some(id)
        {
            return;
        }
        item.integration_job = Some(id.to_owned());
        let job = item.job.clone();
        self.keep(&mut integration, &[&job]).await;
    }

    /// Runs a pass over the integration branch of `key` now, or once more after the one under
    /// way.
    pub(super) fn wake_integration(self: &Arc<Self>, key: &Key) {
        {
            let mut passes = self.integration.passes();
            if let Some(again) = passes.get_mut(key) {
                *again = true;
                return;
            }
            passes.insert(key.clone(), false);
        }
        let team = Arc::clone(self);
        let key = key.clone();
        tokio::spawn(async move {
            loop {
                team.advance(&key).await;
                let mut passes = team.integration.passes();
                match passes.get_mut(&key) {
                    Some(again) if *again => *again = false,
                    _ => {
                        passes.remove(&key);
                        return;
                    }
                }
            }
        });
    }

    /// Git for the goal's integration branch, in `account`'s Linux.
    fn goal_git(&self, account: InstanceId, goal: &str) -> Git<'_> {
        Git {
            linux: self.linux.as_ref(),
            account,
            origin: format!("team:goal:{goal}"),
        }
    }
}
