//! Which roles cover a kind of work (`docs/team-dispatch.md`〈遞補〉), and in which order: the
//! kind earlier in the role's list, then the role that covers fewer kinds, then the team's
//! order of roles (the role tie rule).

use cm_proto::{
    LEAD_ROLE, Team as RoleTeam, TeamEligibility, TeamMemberRef, TeamRole, TeamRolePreset, WorkKind,
};

/// Where `kind` stands in what `role` covers; `None` when it does not cover it, and always for
/// 監工.
pub(in crate::team) fn rank(role: &TeamRole, kind: WorkKind) -> Option<usize> {
    if role.id == LEAD_ROLE {
        return None;
    }
    role.kinds.iter().position(|covered| *covered == kind)
}

/// The roles of `team` covering `kind` that `keep` keeps, best first by the role tie rule.
pub(in crate::team) fn covering(
    team: &RoleTeam,
    kind: WorkKind,
    keep: impl Fn(&TeamRole) -> bool,
) -> Vec<&TeamRole> {
    let mut found: Vec<(usize, usize, usize, &TeamRole)> = team
        .roles
        .iter()
        .enumerate()
        .filter_map(|(order, role)| {
            let rank = rank(role, kind)?;
            keep(role).then_some((rank, role.kinds.len(), order, role))
        })
        .collect();
    found.sort_by_key(|(rank, count, order, _)| (*rank, *count, *order));
    found.into_iter().map(|(.., role)| role).collect()
}

/// The first role covering `kind` that `keep` keeps, else the first covering one of its
/// related kinds, closest first; with whether it was a related one.
pub(in crate::team) fn covering_or_related(
    team: &RoleTeam,
    kind: WorkKind,
    keep: impl Fn(&TeamRole) -> bool,
) -> Option<(&TeamRole, bool)> {
    if let Some(role) = covering(team, kind, &keep).into_iter().next() {
        return Some((role, false));
    }
    kind.related()
        .iter()
        .find_map(|related| covering(team, *related, &keep).into_iter().next())
        .map(|role| (role, true))
}

/// The preset role that covers `kind` until the person changes it: exactly one does.
pub(in crate::team) fn preset_of(kind: WorkKind) -> TeamRolePreset {
    TeamRolePreset::ALL
        .into_iter()
        .find(|preset| preset.default_kinds().contains(&kind))
        .unwrap_or(TeamRolePreset::Coding)
}

/// The kind a role covers first.
pub(in crate::team) fn main_kind(role: &TeamRole) -> Option<WorkKind> {
    role.kinds.first().copied()
}

/// `eligibility` as it reads in `role`: the accounts and agents it names that are not members
/// there are left out, its kinds stay, and nothing left means anyone.
pub(in crate::team) fn eligibility_in(
    eligibility: &TeamEligibility,
    role: &TeamRole,
) -> TeamEligibility {
    eligibility_among(eligibility, |worker| {
        role.members.iter().any(|member| member.worker == *worker)
    })
}

/// [`eligibility_in`] for the role whose members `is_member` tells.
pub(in crate::team) fn eligibility_among(
    eligibility: &TeamEligibility,
    is_member: impl Fn(&TeamMemberRef) -> bool,
) -> TeamEligibility {
    TeamEligibility {
        accounts: eligibility
            .accounts
            .iter()
            .copied()
            .filter(|account| is_member(&TeamMemberRef::Account(*account)))
            .collect(),
        agents: eligibility
            .agents
            .iter()
            .filter(|agent| is_member(&TeamMemberRef::Agent((*agent).clone())))
            .cloned()
            .collect(),
        kinds: eligibility.kinds.clone(),
    }
}
