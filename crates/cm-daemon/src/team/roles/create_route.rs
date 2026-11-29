//! Where each new task goes once dispatch routed it (`docs/team-dispatch.md`〈遞補〉, 「建立的
//! 順序」): the role it queues in, its eligibility narrowed to that role unless it is the named
//! role that has members who fit, or 監工 doing it itself; a task of the same call that waits
//! for one 監工 does itself refuses the call.

use cm_model::InstanceId;
use cm_proto::{
    Team as RoleTeam, TeamEligibility, TeamFallbackStep, TeamJob, TeamNewTask, TeamPlacement,
    TeamRole, TeamSuggestion, TeamWork,
};

use super::super::super::board::Board;
use super::super::super::dispatch::{Routed, SuggestionAsk};
use super::super::super::orders::checks::{Checked, Dependency, check};
use super::super::place::QueueKey;
use super::find_role;

/// One task handed out, as its caller hears of it.
#[derive(Debug, Clone)]
pub(in crate::team) enum Handed {
    /// Queued; its `place.placement` says where and how, as it stands now. `card` is the
    /// suggestion card it waits on (`needs_owner`), when one could be made.
    Queued {
        job: Box<TeamJob>,
        card: Option<Box<TeamSuggestion>>,
    },
    /// Not queued: small and low risk, and nobody could take it, so 監工 does it itself once
    /// the tasks in `after` are accepted (`#2` for a task of the same call, else a task id).
    Lead {
        placement: TeamPlacement,
        after: Vec<String>,
    },
}

/// A new task with where dispatch sent it.
pub(super) enum Planned {
    Queue(Box<Queued>),
    Lead {
        placement: TeamPlacement,
        after: Vec<String>,
    },
}

pub(super) struct Queued {
    pub(super) task: Checked,
    pub(super) role: String,
    /// Whether the team has the role now; a role a card would add does not exist yet.
    pub(super) is_known_role: bool,
    pub(super) work: Option<TeamWork>,
    pub(super) placement: TeamPlacement,
    pub(super) ask: Option<SuggestionAsk>,
}

/// Checks each task in the role it was routed to, in the order of the call.
pub(super) fn plan(
    team: &RoleTeam,
    tasks: Vec<TeamNewTask>,
    works: Vec<Option<TeamWork>>,
    routed: Vec<Routed>,
    board: &Board,
    queue: &QueueKey,
) -> Result<Vec<Planned>, String> {
    if works.len() != tasks.len() || routed.len() != tasks.len() {
        return Err("Claude Manager could not route every task; none was handed out".into());
    }
    let mut planned = Vec::with_capacity(tasks.len());
    for (index, ((mut task, work), routed)) in tasks.into_iter().zip(works).zip(routed).enumerate()
    {
        let shown = |problem: String| format!("task #{}: {problem}", index + 1);
        let named = find_role(team, task.role.as_deref())
            .ok()
            .map(|role| role.id.clone());
        let (placement, ask) = match routed {
            Routed::Lead(placement) => {
                // Checked like any other, though nothing is queued.
                task.eligibility = None;
                let checked = check(task, index, board, queue, &[], &[]).map_err(shown)?;
                let after = checked
                    .depends_on
                    .iter()
                    .map(|dependency| match dependency {
                        Dependency::Existing(id) => id.clone(),
                        Dependency::Earlier(position) => format!("#{position}"),
                    })
                    .collect();
                planned.push(Planned::Lead { placement, after });
                continue;
            }
            Routed::Placed(placement) => (placement, None),
            Routed::NeedsOwner { placement, ask } => (placement, Some(ask)),
        };
        let role_id = placement
            .role
            .clone()
            .ok_or_else(|| shown("Claude Manager could not place it in a role".into()))?;
        let role = team.roles.iter().find(|role| role.id == role_id);
        let (accounts, agents) = role.map(members_of).unwrap_or_default();
        // Only the named role, where a member fits, takes the eligibility as it was given.
        let is_named =
            placement.step == TeamFallbackStep::Named && named.as_deref() == Some(role_id.as_str());
        if !is_named {
            task.eligibility = task
                .eligibility
                .take()
                .and_then(|eligibility| narrowed(eligibility, &accounts, &agents));
        }
        let checked = check(task, index, board, queue, &accounts, &agents).map_err(shown)?;
        planned.push(Planned::Queue(Box::new(Queued {
            task: checked,
            role: role_id,
            is_known_role: role.is_some(),
            work,
            placement,
            ask,
        })));
    }
    refuse_waits_on_lead(&planned)?;
    Ok(planned)
}

/// `eligibility` within another role than the one named: the accounts and agents not in it
/// dropped, the kinds kept; `None` when nothing is left.
fn narrowed(
    mut eligibility: TeamEligibility,
    accounts: &[InstanceId],
    agents: &[String],
) -> Option<TeamEligibility> {
    eligibility
        .accounts
        .retain(|account| accounts.contains(account));
    eligibility.agents.retain(|agent| agents.contains(agent));
    (!eligibility.is_anyone()).then_some(eligibility)
}

/// A task of the call may not wait for one 監工 does itself: that one is never queued.
fn refuse_waits_on_lead(planned: &[Planned]) -> Result<(), String> {
    for (index, task) in planned.iter().enumerate() {
        let Planned::Queue(queued) = task else {
            continue;
        };
        for dependency in &queued.task.depends_on {
            if let Dependency::Earlier(position) = dependency
                && matches!(planned.get(position - 1), Some(Planned::Lead { .. }))
            {
                return Err(format!(
                    "task #{at} depends on #{position}, which you should do yourself: do \
                     #{position} first, then hand out #{at}",
                    at = index + 1
                ));
            }
        }
    }
    Ok(())
}

/// The accounts and agents in `role`, for eligibility.
pub(super) fn members_of(role: &TeamRole) -> (Vec<InstanceId>, Vec<String>) {
    let mut accounts = Vec::new();
    let mut agents = Vec::new();
    for member in &role.members {
        match &member.worker {
            cm_proto::TeamMemberRef::Account(account) => accounts.push(*account),
            cm_proto::TeamMemberRef::Agent(agent) => agents.push(agent.clone()),
        }
    }
    (accounts, agents)
}

#[cfg(test)]
mod tests {
    use cm_proto::TeamWorkerKind;
    use jiff::Timestamp;

    use super::*;

    fn placement(step: TeamFallbackStep, role: Option<&str>) -> TeamPlacement {
        TeamPlacement {
            step,
            role: role.map(str::to_owned),
            from_role: None,
            kind: None,
            worker: None,
            factors: Vec::new(),
            is_pinned: false,
            suggestion: None,
            at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn eligibility_in_another_role_keeps_its_members_and_kinds() {
        let (lucky, other) = (InstanceId::generate(), InstanceId::generate());
        let eligibility = TeamEligibility {
            accounts: vec![lucky, other],
            agents: vec!["a1cx".into()],
            kinds: Vec::new(),
        };
        let kept = narrowed(eligibility.clone(), &[other], &[]).unwrap();
        assert_eq!(kept.accounts, [other]);
        assert!(kept.agents.is_empty());
        assert_eq!(narrowed(eligibility, &[], &[]), None, "nobody left: anyone");
        let kinds = TeamEligibility {
            accounts: vec![lucky],
            kinds: vec![TeamWorkerKind::Codex],
            ..TeamEligibility::default()
        };
        assert_eq!(
            narrowed(kinds, &[], &[]).unwrap().kinds,
            [TeamWorkerKind::Codex]
        );
    }

    #[test]
    fn a_task_waiting_on_one_the_lead_does_refuses_the_call() {
        let checked = |depends_on: Vec<Dependency>| Checked {
            title: "x".into(),
            spec: "y".into(),
            criteria: None,
            priority: cm_proto::TeamPriority::Normal,
            risk: cm_proto::TeamRisk::Normal,
            eligibility: TeamEligibility::default(),
            depends_on,
            base: "HEAD".into(),
            model: None,
            effort: None,
        };
        let queued = |depends_on| {
            Planned::Queue(Box::new(Queued {
                task: checked(depends_on),
                role: "coding".into(),
                is_known_role: true,
                work: None,
                placement: placement(TeamFallbackStep::Named, Some("coding")),
                ask: None,
            }))
        };
        let planned = vec![
            queued(Vec::new()),
            Planned::Lead {
                placement: placement(TeamFallbackStep::Lead, None),
                after: Vec::new(),
            },
            queued(vec![Dependency::Earlier(1)]),
        ];
        assert!(refuse_waits_on_lead(&planned).is_ok());
        let planned = vec![
            queued(Vec::new()),
            Planned::Lead {
                placement: placement(TeamFallbackStep::Lead, None),
                after: Vec::new(),
            },
            queued(vec![Dependency::Earlier(1), Dependency::Earlier(2)]),
        ];
        assert_eq!(
            refuse_waits_on_lead(&planned).unwrap_err(),
            "task #3 depends on #2, which you should do yourself: do #2 first, then hand out #3"
        );
    }
}
