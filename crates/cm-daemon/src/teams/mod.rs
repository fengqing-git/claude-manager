//! Role-based teams (`docs/role-teams.md`): the teams with their roles, members, memory and
//! role pictures, kept in the store. The scheduler (`crate::team`) and the 監工 conversations
//! (`crate::lead`) read them from here: [`Teams::list`], [`Teams::get`], [`Teams::assignments`]
//! and [`Teams::subscribe`] for changes, and the functions of [`data`] for what they keep
//! themselves (packs, activity, holds, task numbers, memory written by 監工).

pub(crate) mod account;
pub(crate) mod budgets;
pub(crate) mod checks;
pub(crate) mod convert;
pub(crate) mod data;
pub(crate) mod dispatch;
pub(crate) mod handlers;
pub(crate) mod integration;
pub(crate) mod matrix;
pub(crate) mod outcomes;
mod picture;
pub(crate) mod profiles;
pub(crate) mod secrets;
mod validate;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use cm_proto::{ApiError, Event, Team, TeamAssignment, TeamMemberRef, TeamMemory};
use cm_store::TeamRecord;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::events::EventBus;
use crate::store_handle::StoreHandle;
use convert::Load;

/// Pictures a person may give roles in a minute, in all teams.
const UPLOADS_PER_MINUTE: usize = 20;

/// Who reports what runs in assignments: tasks (the scheduler) and main conversations (監工).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(
    dead_code,
    reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
)]
pub(crate) enum RunningSource {
    Tasks,
    Goals,
}

/// One assignment: team, role and member.
pub(crate) type AssignmentKey = (String, String, TeamMemberRef);

#[derive(Default)]
struct Running(HashMap<RunningSource, HashMap<AssignmentKey, u32>>);

impl Load for Running {
    fn running(&self, team: &str, role: &str, worker: &TeamMemberRef) -> u32 {
        let key = (team.to_owned(), role.to_owned(), worker.clone());
        self.0
            .values()
            .map(|counts| counts.get(&key).copied().unwrap_or(0))
            .sum()
    }
}

/// The teams as the store keeps them, read once at start and again after every change.
pub(crate) struct Teams {
    store: StoreHandle,
    events: EventBus,
    /// `<data>/teams`: `<team>/roles/<role>.png`.
    folder: PathBuf,
    /// Held while a change is read, made and kept, so changes never overwrite each other.
    writing: tokio::sync::Mutex<()>,
    records: RwLock<Arc<Vec<TeamRecord>>>,
    running: Mutex<Running>,
    /// Goes up whenever a team's settings, roles or members change (not what runs).
    changes: watch::Sender<u64>,
    uploads: Mutex<VecDeque<Instant>>,
}

impl Teams {
    pub(crate) fn new(store: StoreHandle, events: EventBus, data_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            store,
            events,
            folder: data_dir.join("teams"),
            writing: tokio::sync::Mutex::new(()),
            records: RwLock::default(),
            running: Mutex::default(),
            changes: watch::Sender::new(0),
            uploads: Mutex::default(),
        })
    }

    /// Reads the teams; at start, before anything asks.
    pub(crate) async fn load(&self) {
        self.reload(false).await;
    }

    /// Every team, in the order they were made, with what runs now.
    pub(crate) fn list(&self) -> Vec<Team> {
        let records = self.records();
        let running = self.lock_running();
        records
            .iter()
            .map(|record| convert::team_view(record, &*running))
            .collect()
    }

    pub(crate) fn get(&self, team: &str) -> Option<Team> {
        let records = self.records();
        let running = self.lock_running();
        records
            .iter()
            .find(|record| record.id == team)
            .map(|record| convert::team_view(record, &*running))
    }

    /// Changes whenever a team's settings, roles or members change, not when what runs does.
    pub(crate) fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    #[allow(
        dead_code,
        reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
    )]
    /// Every role `worker` is in, team by team in the teams' order.
    pub(crate) fn assignments(&self, worker: &TeamMemberRef) -> Vec<TeamAssignment> {
        self.list()
            .into_iter()
            .flat_map(|team| {
                let id = team.id;
                team.roles.into_iter().filter_map(move |role| {
                    role.members
                        .into_iter()
                        .find(|member| &member.worker == worker)
                        .map(|member| TeamAssignment {
                            team: id.clone(),
                            role: role.id.clone(),
                            concurrency: member.concurrency,
                            running: member.running,
                        })
                })
            })
            .collect()
    }

    #[allow(
        dead_code,
        reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
    )]
    /// Every member somewhere, with all its assignments: the account rows' badge
    /// («在 2 個團隊擔任：程式設計、測試»). Accounts and agents in the order they first appear.
    pub(crate) fn all_assignments(&self) -> Vec<(TeamMemberRef, Vec<TeamAssignment>)> {
        let mut workers: Vec<(TeamMemberRef, Vec<TeamAssignment>)> = Vec::new();
        for team in self.list() {
            for role in team.roles {
                for member in role.members {
                    let assignment = TeamAssignment {
                        team: team.id.clone(),
                        role: role.id.clone(),
                        concurrency: member.concurrency,
                        running: member.running,
                    };
                    match workers
                        .iter_mut()
                        .find(|(worker, _)| *worker == member.worker)
                    {
                        Some((_, assignments)) => assignments.push(assignment),
                        None => workers.push((member.worker, vec![assignment])),
                    }
                }
            }
        }
        workers
    }

    #[allow(
        dead_code,
        reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
    )]
    /// Replaces what `source` says runs in each assignment; the teams whose numbers changed are
    /// announced.
    pub(crate) fn set_running(&self, source: RunningSource, counts: HashMap<AssignmentKey, u32>) {
        let before = self.list();
        {
            let mut running = self.lock_running();
            let counts: HashMap<AssignmentKey, u32> =
                counts.into_iter().filter(|(_, count)| *count > 0).collect();
            if running
                .0
                .get(&source)
                .map_or(counts.is_empty(), |old| *old == counts)
            {
                return;
            }
            running.0.insert(source, counts);
        }
        self.announce(&before, &self.list());
    }

    pub(crate) async fn memory(&self, team: &str) -> Result<TeamMemory, ApiError> {
        data::memory(&self.store, team).await
    }

    /// Reads `team` from the store, lets `edit` change it, keeps it and tells everyone. `edit`
    /// refuses by answering an error; nothing is kept then.
    pub(crate) async fn change(
        &self,
        team: &str,
        edit: impl FnOnce(&mut TeamRecord) -> Result<(), ApiError> + Send,
    ) -> Result<Team, ApiError> {
        let _writing = self.writing.lock().await;
        let id = team.to_owned();
        let mut record = self
            .store
            .call(move |store| store.team(&id))
            .await?
            .ok_or_else(|| team_not_found(team))?;
        edit(&mut record)?;
        record.updated_at = Timestamp::now();
        self.store
            .call(move |store| store.save_team(&record))
            .await?;
        self.refresh(true).await;
        self.get(team).ok_or_else(|| team_not_found(team))
    }

    /// Adds a team and tells everyone.
    pub(crate) async fn add(&self, record: TeamRecord) -> Result<Team, ApiError> {
        let _writing = self.writing.lock().await;
        let id = record.id.clone();
        self.store
            .call(move |store| store.create_team(&record))
            .await?;
        self.refresh(true).await;
        self.get(&id).ok_or_else(|| team_not_found(&id))
    }

    /// Deletes a team from the store with what it keeps; its pictures go too.
    pub(crate) async fn remove(&self, team: &str) -> Result<(), ApiError> {
        let _writing = self.writing.lock().await;
        let id = team.to_owned();
        let deleted = self
            .store
            .call(move |store| store.delete_team(&id))
            .await?
            .ok_or_else(|| team_not_found(team))?;
        if !deleted.is_empty() {
            tracing::warn!(
                team,
                tasks = deleted.len(),
                "deleted tasks the board did not hold with their team"
            );
        }
        let folder = self.folder.clone();
        let id = team.to_owned();
        let removed = tokio::task::spawn_blocking(move || picture::remove_team(&folder, &id)).await;
        if let Ok(Err(error)) = removed {
            tracing::warn!(team, error = %crate::errors::Chain(&error), "could not remove a team's pictures");
        }
        self.refresh(false).await;
        self.changes.send_modify(|revision| *revision += 1);
        self.events.publish(Event::TeamsRemoved(cm_proto::Removed {
            id: team.to_owned(),
        }));
        Ok(())
    }

    /// Reads every team again: what changed behind the teams' back (names, a deleted account
    /// or agent) shows, and with `announce` every team that looks different is announced.
    pub(crate) async fn reload(&self, announce: bool) {
        let _writing = self.writing.lock().await;
        self.refresh(announce).await;
    }

    /// [`Self::reload`] while holding `writing`, so an older read never replaces a newer one.
    async fn refresh(&self, announce: bool) {
        let records = match self.store.call(|store| store.list_teams()).await {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the teams");
                return;
            }
        };
        let before = self.list();
        let changed = *self.records() != records;
        *self.records.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(records);
        if changed {
            self.changes.send_modify(|revision| *revision += 1);
        }
        if announce {
            self.announce(&before, &self.list());
        }
    }

    /// Reads the teams again when an account or agent changes, so members' names follow and
    /// those that went leave their roles.
    pub(crate) fn follow(self: &Arc<Self>, shutdown: CancellationToken) {
        let teams = Arc::clone(self);
        let mut events = self.events.subscribe();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => event,
                };
                let is_stale = match &event {
                    Ok(event) => teams.is_stale_after(event),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                if is_stale {
                    teams.reload(true).await;
                }
            }
        });
    }

    /// Whether `event` changes what the teams show: a member's name, or a member or the
    /// account a team is called after going away.
    fn is_stale_after(&self, event: &Event) -> bool {
        let records = self.records();
        let members = || {
            records
                .iter()
                .flat_map(|team| team.roles.iter().flat_map(|role| &role.members))
        };
        match event {
            Event::InstanceChanged(view) => {
                let (id, name) = (view.instance.id, view.instance.name.as_str());
                members().any(|member| {
                    member.worker == cm_store::TeamWorkerRecord::Account(id) && member.name != name
                })
            }
            Event::InstanceRemoved(removed) => {
                records
                    .iter()
                    .any(|team| team.from_account == Some(removed.id))
                    || members().any(|member| {
                        member.worker == cm_store::TeamWorkerRecord::Account(removed.id)
                    })
            }
            Event::TeamAgents(agents) => members().any(|member| match &member.worker {
                cm_store::TeamWorkerRecord::Agent(id) => !agents
                    .iter()
                    .any(|agent| agent.id == *id && agent.name == member.name),
                cm_store::TeamWorkerRecord::Account(_) => false,
            }),
            _ => false,
        }
    }

    #[allow(
        dead_code,
        reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
    )]
    pub(crate) fn store(&self) -> &StoreHandle {
        &self.store
    }

    #[allow(
        dead_code,
        reason = "read by the scheduler and 監工, parts B and C of docs/role-teams.md"
    )]
    pub(crate) fn events(&self) -> &EventBus {
        &self.events
    }

    fn records(&self) -> Arc<Vec<TeamRecord>> {
        Arc::clone(&self.records.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn lock_running(&self) -> std::sync::MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn announce(&self, before: &[Team], after: &[Team]) {
        for team in after {
            if !before.contains(team) {
                self.events
                    .publish(Event::TeamsChanged(Box::new(team.clone())));
            }
        }
    }

    /// Whether another picture may be taken now; refused past [`UPLOADS_PER_MINUTE`].
    fn take_upload(&self) -> bool {
        let mut uploads = self.uploads.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        while uploads
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(60))
        {
            uploads.pop_front();
        }
        if uploads.len() >= UPLOADS_PER_MINUTE {
            return false;
        }
        uploads.push_back(now);
        true
    }
}

pub(crate) fn team_not_found(team: &str) -> ApiError {
    ApiError::not_found("team", team)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
