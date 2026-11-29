//! Where the team module reads the role-based teams from (part A keeps them,
//! `crate::teams`): their roles and members, their memory, and the members the person paused
//! (暫停這位成員). The daemon's own [`crate::teams::Teams`] answers when the team module runs
//! in the daemon; tests read the store straight.

use std::collections::{BTreeSet, HashMap};

use cm_proto::{Team as RoleTeam, TeamMemberRef, TeamMemory};

use super::super::Team;
use super::super::scheduler::plan::WorkerKey;
use crate::teams::RunningSource;

impl Team {
    /// Every team, in the order they were made; none when they cannot be read.
    pub(in crate::team) async fn role_teams(&self) -> Vec<RoleTeam> {
        self.read_role_teams().await.unwrap_or_default()
    }

    /// Every team; `None` when they cannot be read (which is not the same as none).
    pub(in crate::team) async fn read_role_teams(&self) -> Option<Vec<RoleTeam>> {
        if let Some(teams) = self.linux.teams() {
            return Some(teams.list());
        }
        crate::teams::data::list(&self.store)
            .await
            .inspect_err(|error| tracing::warn!(code = %error.code, "cannot read the teams"))
            .ok()
    }

    /// Forgets the tasks of teams that are gone: `teams.delete` deleted them with the team,
    /// but one handed out meanwhile may still be on the board. One still running is cancelled.
    pub(in crate::team) fn forget_team_tasks(&self, gone: &BTreeSet<String>) {
        let mut board = self.board();
        let ids = board
            .ids(|job| super::place::role_of(job).is_some_and(|(team, _)| gone.contains(team)));
        for id in ids {
            let is_running = board.get(&id).is_some_and(|entry| entry.wish.is_some());
            if is_running {
                if let Some(wish) = board.get(&id).and_then(|entry| entry.wish.as_ref()) {
                    wish.send_replace(super::super::board::Wish::Cancel);
                }
                continue;
            }
            board.remove(&id);
            tracing::info!(job = id, "forgot a task of a deleted team");
        }
    }

    pub(in crate::team) async fn role_team(&self, id: &str) -> Option<RoleTeam> {
        if let Some(teams) = self.linux.teams() {
            return teams.get(id);
        }
        self.role_teams()
            .await
            .into_iter()
            .find(|team| team.id == id)
    }

    /// The team's memory, if it has any.
    pub(in crate::team) async fn team_memory(&self, team: &str) -> Option<TeamMemory> {
        crate::teams::data::memory(&self.store, team)
            .await
            .ok()
            .filter(|memory| !memory.text.trim().is_empty())
    }

    /// The members the person paused, in every team.
    pub(in crate::team) async fn held_workers(&self) -> BTreeSet<TeamMemberRef> {
        crate::teams::data::holds(&self.store)
            .await
            .map(|holds| holds.into_iter().collect())
            .unwrap_or_else(|error| {
                tracing::warn!(code = %error.code, "cannot read the paused members");
                BTreeSet::new()
            })
    }

    /// Pauses `worker` in every team or lets it work again; whether that changed anything.
    pub(in crate::team) async fn keep_hold(
        &self,
        worker: &TeamMemberRef,
        is_held: bool,
    ) -> Result<bool, String> {
        crate::teams::data::set_hold(&self.store, worker, is_held)
            .await
            .map_err(|error| {
                tracing::warn!(code = %error.code, "cannot keep a member's pause");
                "Claude Manager could not keep that".to_owned()
            })
    }

    /// Tells the teams what runs in each assignment now, for `TeamMember::running`.
    pub(in crate::team) fn tell_running(&self) {
        let Some(teams) = self.linux.teams() else {
            return;
        };
        let mut counts: HashMap<crate::teams::AssignmentKey, u32> = HashMap::new();
        for entry in self.board().entries() {
            if !super::super::board::is_active(entry.job.state) {
                continue;
            }
            let (Some((team, role)), Some(worker)) =
                (entry.role(), super::super::finish::worker_key(entry))
            else {
                continue;
            };
            let key = (
                team.to_owned(),
                role.to_owned(),
                TeamMemberRef::from(&worker),
            );
            *counts.entry(key).or_default() += 1;
        }
        teams.set_running(RunningSource::Tasks, counts);
    }
}

#[cfg(test)]
impl Team {
    /// Keeps `team` in the store as part A would, made or changed. Tests only.
    pub(in crate::team) async fn put_role_team(&self, team: RoleTeam) {
        self.store
            .call(move |store| {
                store_team(store, &team);
                Ok(())
            })
            .await
            .unwrap();
        self.kick();
    }
}

/// Keeps `team` in the store as part A would, made or changed. Tests only.
#[cfg(test)]
pub(in crate::team) fn store_team(store: &mut cm_store::Store, team: &RoleTeam) {
    use crate::teams::convert::{stored_avatar, worker_record};
    let record = cm_store::TeamRecord {
        id: team.id.clone(),
        name: team.name.clone(),
        from_account: team.from_account,
        folders: team.folders.clone(),
        five_hour_switches: team.rules.five_hour_switches,
        failures_switch: team.rules.failures_switch,
        failures_before_switch: team.rules.failures_before_switch,
        factory_running: team.factory_running,
        dispatch: crate::teams::convert::stored_dispatch(&team.dispatch),
        roles: team
            .roles
            .iter()
            .map(|role| cm_store::TeamRoleRecord {
                id: role.id.clone(),
                preset: role.preset.map(|preset| preset.id().to_owned()),
                name: role.name.clone(),
                duty: role.duty.clone(),
                avatar: stored_avatar(&role.avatar),
                model: role.model.clone(),
                effort: role.effort.clone(),
                five_hour_switches: role.rules.five_hour_switches,
                failures_switch: role.rules.failures_switch,
                kinds: crate::teams::convert::stored_kinds(
                    role.has_own_kinds.then_some(role.kinds.as_slice()),
                ),
                members: role
                    .members
                    .iter()
                    .map(|member| cm_store::TeamMemberRecord {
                        worker: worker_record(&member.worker),
                        name: member.name.clone(),
                        concurrency: member.concurrency,
                        model: member.model.clone(),
                        effort: member.effort.clone(),
                    })
                    .collect(),
            })
            .collect(),
        created_at: team.created_at,
        updated_at: team.updated_at,
    };
    let exists = store.team(&team.id).ok().flatten().is_some();
    if exists {
        store.save_team(&record).unwrap();
    } else {
        store.create_team(&record).unwrap();
    }
}

impl WorkerKey {
    /// Whether `held` names this worker.
    pub(in crate::team) fn is_in(&self, held: &BTreeSet<TeamMemberRef>) -> bool {
        held.contains(&TeamMemberRef::from(self))
    }
}
