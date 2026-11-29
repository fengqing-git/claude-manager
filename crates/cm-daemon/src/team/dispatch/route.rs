//! The fallback chain (`docs/team-dispatch.md`〈遞補〉): where a task goes, from what the
//! team, its members' profiles and what runs now say. Nothing here waits or writes.
//!
//! 0. A named role with a member that fits the task (`named`); a named member's role.
//! 1. A role covering the task's kind with such a member (`role`), by the role tie rule.
//! 2. A role covering a related kind, closest first (`related_role`).
//! 3. A free member of another role able to do the kind, when the team allows it (`borrowed`).
//! 4. 監工 itself, for its own small, low-risk, short work.
//! 5. A suggestion card for the person; the task waits in the role it would fill.

use std::cell::RefCell;
use std::collections::HashSet;

use cm_proto::{
    LEAD_ROLE, TaskPlatform, TaskSize, Team as RoleTeam, TeamEligibility, TeamFallbackStep,
    TeamMemberName, TeamMemberRef, TeamPlacement, TeamRisk, TeamRole, TeamWorkerProfile, WorkKind,
};
use jiff::Timestamp;

use super::super::board::Board;
use super::super::roles::create::find_role;
use super::super::scheduler::plan::{WorkerKey, World};
use super::super::scheduler::roles::{Tally, TeamView};
use super::kinds::{covering_or_related, eligibility_in, main_kind};
use super::profile::{Needs, agent_kind, engine};
use super::{RouteAsk, Routed};
use crate::teams::profiles::this_platform;

/// What routing reads, read once for a batch of tasks.
pub(in crate::team) struct Chain<'a> {
    pub(in crate::team) team: &'a RoleTeam,
    pub(in crate::team) world: &'a World,
    pub(in crate::team) tally: &'a Tally,
    pub(in crate::team) board: &'a Board,
    /// Every account and agent on this computer with its own default profile, for the
    /// suggestion card.
    pub(in crate::team) profiles: &'a [TeamWorkerProfile],
    pub(in crate::team) now: Timestamp,
    /// Members lent earlier in the batch: each is lent once a batch.
    pub(in crate::team) lent: RefCell<HashSet<(String, WorkerKey)>>,
}

impl<'a> Chain<'a> {
    pub(in crate::team) fn new(
        team: &'a RoleTeam,
        world: &'a World,
        tally: &'a Tally,
        board: &'a Board,
        profiles: &'a [TeamWorkerProfile],
    ) -> Self {
        Self {
            team,
            world,
            tally,
            board,
            profiles,
            now: world.now,
            lent: RefCell::default(),
        }
    }

    /// The scheduler's view of the team, for who is free now.
    pub(in crate::team) fn view(&self) -> Option<&'a TeamView> {
        self.world.teams.get(&self.team.id)
    }

    /// Routes `ask`. `again` routes a task out of that role again (from step 1, never to 監工):
    /// its kind, else the role's main kind.
    pub(in crate::team) fn route(
        &self,
        ask: &RouteAsk<'_>,
        again: Option<&str>,
    ) -> Result<Routed, String> {
        let anyone = TeamEligibility::default();
        let eligibility = ask.eligibility.unwrap_or(&anyone);
        let wanted = Needs::of(ask.work);
        // Nobody on this computer could ever build or test for it.
        if let Some(refusal) = super::platform::unserved(wanted.platform, this_platform()) {
            return Err(refusal);
        }
        let asked_kind = ask.work.and_then(|work| work.kind);
        let (kind, from_role) = match again {
            Some(from) => {
                let role = self.team.roles.iter().find(|role| role.id == from);
                (
                    asked_kind.or_else(|| role.and_then(main_kind)),
                    Some(from.to_owned()),
                )
            }
            None => {
                if let Some(worker) = ask.worker {
                    return self.delegated(ask, worker, wanted);
                }
                match ask.role {
                    Some(named) => {
                        let role = find_role(self.team, Some(named))?;
                        if self.has_fitting(role, eligibility, wanted) {
                            return Ok(Routed::Placed(self.placement(
                                TeamFallbackStep::Named,
                                Some(role.id.clone()),
                                None,
                                asked_kind,
                                None,
                            )));
                        }
                        (
                            asked_kind.or_else(|| main_kind(role)),
                            Some(role.id.clone()),
                        )
                    }
                    None => (
                        Some(asked_kind.ok_or("give the task a kind, or name its role")?),
                        None,
                    ),
                }
            }
        };
        let Some(kind) = kind else {
            return Ok(self.needs_owner(ask, None, from_role, eligibility));
        };
        if let Some((role, is_related)) = covering_or_related(self.team, kind, |role| {
            self.has_fitting(role, &eligibility_in(eligibility, role), wanted)
        }) {
            let step = if is_related {
                TeamFallbackStep::RelatedRole
            } else {
                TeamFallbackStep::Role
            };
            return Ok(Routed::Placed(self.placement(
                step,
                Some(role.id.clone()),
                from_role,
                Some(kind),
                None,
            )));
        }
        if self.team.dispatch.allow_borrowing
            && let Some((role, member)) = self.borrow(ask, kind, eligibility)
        {
            return Ok(Routed::Placed(self.placement(
                TeamFallbackStep::Borrowed,
                Some(role),
                from_role,
                Some(kind),
                Some(member),
            )));
        }
        if again.is_none() && self.lead_does_it(ask) {
            return Ok(Routed::Lead(self.placement(
                TeamFallbackStep::Lead,
                None,
                from_role,
                Some(kind),
                None,
            )));
        }
        Ok(self.needs_owner(ask, Some(kind), from_role, eligibility))
    }

    pub(in crate::team) fn placement(
        &self,
        step: TeamFallbackStep,
        role: Option<String>,
        from_role: Option<String>,
        kind: Option<WorkKind>,
        worker: Option<TeamMemberName>,
    ) -> TeamPlacement {
        TeamPlacement {
            step,
            role,
            from_role,
            kind,
            worker,
            factors: Vec::new(),
            is_pinned: false,
            suggestion: None,
            at: self.now,
        }
    }

    /// `delegate` named a member: its role is the named one, whatever it can do; only its
    /// engine must be the one the task asks for, and it must build and test for its platform.
    fn delegated(
        &self,
        ask: &RouteAsk<'_>,
        worker: &TeamMemberRef,
        wanted: Needs,
    ) -> Result<Routed, String> {
        let role = match ask.role {
            Some(named) => find_role(self.team, Some(named))?,
            None => self
                .team
                .roles
                .iter()
                .find(|role| {
                    role.id != LEAD_ROLE
                        && role.members.iter().any(|member| member.worker == *worker)
                })
                .ok_or("that member is in no role of the team that takes tasks")?,
        };
        let member = role
            .members
            .iter()
            .find(|member| member.worker == *worker)
            .ok_or("that member is not in the role the task names")?;
        if let Some((_, refusal)) =
            unfit(self.world, &WorkerKey::from(worker), &member.name, wanted)
        {
            return Err(refusal);
        }
        Ok(Routed::Placed(self.placement(
            TeamFallbackStep::Named,
            Some(role.id.clone()),
            None,
            ask.work.and_then(|work| work.kind),
            Some(TeamMemberName {
                worker: worker.clone(),
                name: member.name.clone(),
            }),
        )))
    }

    /// Whether `role` has a member that could ever take a task with `eligibility` needing
    /// `wanted`: its permanent conditions, not whether it is free now.
    pub(in crate::team) fn has_fitting(
        &self,
        role: &TeamRole,
        eligibility: &TeamEligibility,
        wanted: Needs,
    ) -> bool {
        role.id != LEAD_ROLE
            && role
                .members
                .iter()
                .any(|member| self.fits(&WorkerKey::from(&member.worker), eligibility, wanted))
    }

    /// Whether `worker` passes a task's permanent conditions: its eligibility, engine and
    /// platform.
    pub(in crate::team) fn fits(
        &self,
        worker: &WorkerKey,
        eligibility: &TeamEligibility,
        wanted: Needs,
    ) -> bool {
        super::super::scheduler::roles::fits_worker(
            eligibility,
            worker,
            agent_kind(self.world, worker),
        ) && wanted.are_met_by(self.world, worker)
    }

    /// Step 4: 監工's own task, small, low risk and short enough, where the team lets it, and
    /// for Linux (or any platform): 監工 works in its account's Linux.
    fn lead_does_it(&self, ask: &RouteAsk<'_>) -> bool {
        let policy = &self.team.dispatch;
        let Some(work) = ask.work else {
            return false;
        };
        ask.is_from_lead
            && matches!(
                work.platform.unwrap_or_default(),
                TaskPlatform::Any | TaskPlatform::Linux
            )
            && policy.lead_does_small
            && work.size == Some(TaskSize::Small)
            && ask.risk == TeamRisk::Low
            && work
                .estimate_minutes
                .is_some_and(|minutes| minutes <= policy.lead_max_minutes)
    }
}

/// Why `worker` (named `name`) could never take a task that needs `wanted`, as `delegate` and
/// 監工's `reassign {to}` refuse it: a reason code and the words 監工 reads.
pub(in crate::team) fn unfit(
    world: &World,
    worker: &WorkerKey,
    name: &str,
    wanted: Needs,
) -> Option<(&'static str, String)> {
    let name = super::super::stream::clean(name, 40);
    if let Some(engine_wanted) = wanted.engine
        && engine(world, worker) != Some(engine_wanted)
    {
        return Some((
            "engine_mismatch",
            format!(
                "{name} does not run {}, the engine the task asks for",
                crate::teams::convert::word(&engine_wanted)
            ),
        ));
    }
    if !super::platform::serves(wanted.platform, &world.profiles.platforms(worker).1) {
        return Some((
            "platform_mismatch",
            format!(
                "{name} cannot build or test on {}",
                super::platform::named(wanted.platform)
            ),
        ));
    }
    None
}
