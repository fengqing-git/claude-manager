//! `teams.placeTask` (`docs/team-dispatch.md`〈方法與事件一覽〉): the person moves a task that
//! waits, paused or failed to another role or member, or pins it to a member; or unpins it and
//! lets Claude Manager route it again. What the person placed stays until they move it again.

use std::sync::Arc;

use cm_proto::{
    ApiError, HostAgentKind, LEAD_ROLE, PlaceTeamTask, Team as RoleTeam, TeamAttemptCause,
    TeamEligibility, TeamFallbackStep, TeamHistoryEntry, TeamJob, TeamJobState, TeamMemberName,
    TeamMemberRef, TeamPlacement, TeamReassigned, TeamRole, TeamSpeaker, TeamWorker, WorkerEngine,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::finish::worker_key;
use super::super::handlers::answer;
use super::super::jobs::{Refusal, refused_for};
use super::super::orders::is_waiting;
use super::super::orders::queue::{has_no_worktree, to_role, unpin};
use super::super::orders::review::may_move;
use super::super::roles::create::find_role;
use super::super::roles::duty;
use super::super::scheduler::plan::WorkerKey;
use super::Again;
use crate::daemon::Daemon;
use crate::teams::convert::{from_word, word};
use crate::teams::profiles::engine_of;

pub(crate) async fn place_task(
    daemon: &Daemon,
    params: PlaceTeamTask,
) -> Result<TeamJob, ApiError> {
    if params.pin && params.worker.is_none() {
        return Err(
            ApiError::invalid_request("pin needs the member to pin it to")
                .with_param("field", "worker")
                .with_param("reason", "pin_without_worker"),
        );
    }
    let job = params.job.clone();
    answer(&job, daemon.team.place_task(params).await)
}

impl Team {
    pub(in crate::team) async fn place_task(
        self: &Arc<Self>,
        params: PlaceTeamTask,
    ) -> Result<TeamJob, Refusal> {
        let id = params.job.clone();
        let (team_id, current) = {
            let board = self.board();
            let entry = board.get(&id).ok_or(Refusal::Unknown)?;
            let (team, role) = entry.role().ok_or_else(|| {
                refused_for("not_a_team_task", "only a task of a team can be placed")
            })?;
            may_move(entry.job.state)?;
            (team.to_owned(), role.to_owned())
        };
        let team = self
            .role_team(&team_id)
            .await
            .ok_or_else(|| refused_for("team_deleted", "the task's team was deleted"))?;
        if params.role.is_none() && params.worker.is_none() {
            return self.unpin_task(&id).await;
        }
        let target = match params.role.as_deref() {
            Some(named) => target_role(&team, named)?.clone(),
            None => team
                .roles
                .iter()
                .find(|role| role.id == current)
                .cloned()
                .ok_or_else(|| {
                    refused_for(
                        "not_in_role",
                        "the task waits for a role the team does not have yet; name its role",
                    )
                })?,
        };
        let member = match &params.worker {
            Some(worker) => Some(
                target
                    .members
                    .iter()
                    .find(|member| member.worker == *worker)
                    .cloned()
                    .ok_or_else(|| {
                        refused_for("not_in_role", "that worker is not a member of the role")
                    })?,
            ),
            None => None,
        };
        // The engine the task asks for is a hard condition: a member of another one would
        // never be given it.
        if let Some(member) = &member {
            self.check_engine(&id, &member.worker, &member.name).await?;
        }
        // Handed to it now, not pinned: as `team.reassign {to}`, it must be able to take it.
        if let Some(member) = member.as_ref().filter(|_| !params.pin) {
            self.may_take_now(&team.id, &target.id, member)
                .await
                .map_err(|why| refused_for(why.reason, &why.text))?;
        }
        let worker = member.as_ref().map(|member| TeamMemberName {
            worker: member.worker.clone(),
            name: member.name.clone(),
        });
        let reassigned = {
            let mut board = self.board();
            if target.id != current {
                self.may_hand_to_role(&board, &team.id, &target.id)
                    .map_err(|text| refused_for("role_removed", &text))?;
            }
            let entry = board.get_mut(&id).ok_or(Refusal::Unknown)?;
            may_move(entry.job.state)?;
            let state = entry.job.state;
            let kinds = entry.job.eligibility.kinds.clone();
            let left = worker_key(entry);
            let from = TeamWorker {
                helper: entry.job.helper,
                agent: entry.job.agent.clone(),
                name: entry.job.helper_name.clone(),
            };
            let context_lost =
                entry.session.is_none() || entry.job.cleaned || entry.job.agent.is_some();
            let to = worker
                .as_ref()
                .map(|worker| WorkerKey::from(&worker.worker));
            let is_unplaced = has_no_worktree(entry);
            if target.id != current {
                to_role(entry, target.id.clone(), is_unplaced);
            }
            // Who may take it is the person's choice now: only its kinds of worker stay.
            entry.job.eligibility = TeamEligibility {
                kinds,
                ..TeamEligibility::default()
            };
            if let Some(to) = &to {
                entry.failed_members.remove(to);
                if entry.avoid.as_ref() == Some(to) {
                    entry.avoid = None;
                    entry.avoid_cause = None;
                }
            }
            // Its work goes on with someone else, from its branch: as `team.reassign {to}`.
            let leaves = left.filter(|left| to.as_ref() != Some(left));
            let reassigned = match leaves {
                Some(_) if is_unplaced => {
                    unpin(entry);
                    None
                }
                Some(left) if to.is_some() || target.id != current => {
                    if worker_key(entry).is_some() {
                        entry.avoid = Some(left);
                        entry.job.helper = None;
                        entry.job.agent = None;
                    }
                    entry.run_cause = (TeamAttemptCause::Task, None);
                    entry.run_by = None;
                    Some(TeamReassigned {
                        by: TeamSpeaker::User,
                        from,
                        context_lost,
                        cause: None,
                        to: None,
                        at: Timestamp::now(),
                    })
                }
                _ => None,
            };
            if !is_waiting(state) {
                entry.job.state = TeamJobState::Queued;
            }
            entry.note = None;
            let place = entry.job.place.as_mut().ok_or(Refusal::Unknown)?;
            let old = place.placement.take();
            let kind = place
                .work
                .as_ref()
                .and_then(|work| work.kind)
                .or_else(|| old.as_ref().and_then(|old| old.kind));
            // The person's choice: no role it came from for having nobody.
            place.placement = Some(TeamPlacement {
                step: TeamFallbackStep::Owner,
                role: Some(target.id.clone()),
                from_role: None,
                kind,
                worker,
                factors: Vec::new(),
                is_pinned: params.pin,
                suggestion: None,
                at: Timestamp::now(),
            });
            *board.waits_mut(&id) = super::super::board::Waits::default();
            reassigned
        };
        // The person moved it to a member: its rejections count afresh, at its level.
        if params.worker.is_some() {
            self.reset_rejections(&id).await;
        }
        self.placed(&team.id, &id, reassigned).await
    }

    /// Unpins the task and lets Claude Manager route it again.
    async fn unpin_task(self: &Arc<Self>, id: &str) -> Result<TeamJob, Refusal> {
        let team = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            let team = entry.role().map(|(team, _)| team.to_owned());
            if let Some(placement) = entry
                .job
                .place
                .as_mut()
                .and_then(|place| place.placement.as_mut())
            {
                placement.is_pinned = false;
            }
            team.ok_or(Refusal::Unknown)?
        };
        self.keep_dispatch(id).await;
        self.route_task_again(id, Again::Unpinned).await;
        self.placed(&team, id, None).await
    }

    /// Keeps and tells what placing task `id` changed, takes it off the cards it waited on,
    /// and lets it start if it may.
    async fn placed(
        self: &Arc<Self>,
        team: &str,
        id: &str,
        reassigned: Option<TeamReassigned>,
    ) -> Result<TeamJob, Refusal> {
        let job = self
            .change(id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        self.keep_dispatch(id).await;
        if let Some(reassigned) = reassigned {
            self.add_history(id, TeamHistoryEntry::Reassigned(reassigned))
                .await;
        }
        if let Err(error) =
            crate::teams::dispatch::settle(&self.store, &self.events, team, &[id.to_owned()]).await
        {
            tracing::warn!(team, code = %error.code, "could not settle the suggestions");
        }
        tracing::info!(job = id, "the person placed a task");
        self.schedule().await;
        Ok(self.job(id).unwrap_or(job))
    }
}

impl Team {
    /// Whether `worker` runs the engine task `id` asks for, if it asks for one.
    pub(in crate::team) async fn check_engine(
        &self,
        id: &str,
        worker: &TeamMemberRef,
        name: &str,
    ) -> Result<(), Refusal> {
        let wanted = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref()?.work.as_ref()?.engine);
        let Some(wanted) = wanted else {
            return Ok(());
        };
        let runs = match worker {
            TeamMemberRef::Account(_) => Some(WorkerEngine::Claude),
            TeamMemberRef::Agent(agent) => {
                let agent = agent.clone();
                self.store
                    .call(move |store| store.host_agent(&agent))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|record| from_word::<HostAgentKind>(&record.kind))
                    .map(engine_of)
            }
        };
        if runs == Some(wanted) {
            return Ok(());
        }
        Err(refused_for(
            "engine_mismatch",
            &format!(
                "{} does not run {}, the engine the task asks for; change the task's engine or \
                 pick a member that runs it",
                super::super::stream::clean(name, 40),
                word(&wanted)
            ),
        ))
    }
}

/// The role `named` names in `team`: never 監工.
fn target_role<'a>(team: &'a RoleTeam, named: &str) -> Result<&'a TeamRole, Refusal> {
    find_role(team, Some(named)).map_err(|text| {
        let wanted = named.trim().to_lowercase();
        let is_lead = team.roles.iter().any(|role| {
            role.id == LEAD_ROLE
                && (role.id == wanted
                    || duty::role_name(role).to_lowercase() == wanted
                    || role
                        .name
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase() == wanted))
        });
        refused_for(if is_lead { "lead_role" } else { "unknown_role" }, &text)
    })
}
