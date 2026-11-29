//! Step 5 of the fallback chain (`docs/team-dispatch.md`〈建議卡怎麼選〉): what the card asks
//! the person, and the role the task waits in meanwhile. The card names a worker only to the
//! person; 監工 hears what is missing, never who.

use std::cmp::Reverse;

use cm_proto::{
    LEAD_ROLE, TeamEligibility, TeamFallbackStep, TeamMemberName, TeamMemberRef, TeamRole,
    TeamSuggestionAction, TeamWorkerProfile, WorkKind,
};

use super::kinds::{covering, preset_of};
use super::profile::{Needs, profile_can_do};
use super::route::Chain;
use super::score::cost;
use super::{RouteAsk, Routed, SuggestionAsk};

impl Chain<'_> {
    /// The task waits for the person: in the role the card would fill.
    pub(in crate::team) fn needs_owner(
        &self,
        ask: &RouteAsk<'_>,
        kind: Option<WorkKind>,
        from_role: Option<String>,
        eligibility: &TeamEligibility,
    ) -> Routed {
        let (role, action) = self.card(ask, kind, from_role.as_deref(), eligibility);
        Routed::NeedsOwner {
            placement: self.placement(
                TeamFallbackStep::NeedsOwner,
                Some(role),
                from_role,
                kind,
                None,
            ),
            ask: SuggestionAsk { kind, action },
        }
    }

    /// What the card offers, with the role the task waits in.
    fn card(
        &self,
        ask: &RouteAsk<'_>,
        kind: Option<WorkKind>,
        from_role: Option<&str>,
        eligibility: &TeamEligibility,
    ) -> (String, TeamSuggestionAction) {
        let team = self.team;
        let find = |id: &str| team.roles.iter().find(|role| role.id == id);
        // A role covers the kind but nobody in it can take the task; without a kind, the role
        // the task named.
        let target = match kind {
            Some(kind) => covering(team, kind, |_| true).into_iter().next(),
            None => from_role.and_then(find),
        };
        // Whether the card offers someone strong at the kind.
        let mut is_strong = false;
        let action = match (target, kind) {
            (Some(role), _) => match self.pick_worker(ask, kind, &role.id) {
                Some((worker, strong)) => {
                    is_strong = strong;
                    TeamSuggestionAction::AddMember {
                        role: role.id.clone(),
                        worker,
                    }
                }
                None => TeamSuggestionAction::OpenLineup {
                    role: Some(role.id.clone()),
                },
            },
            (None, Some(kind)) => {
                let preset = preset_of(kind);
                match find(preset.id()) {
                    None => {
                        let worker = self.pick_worker(ask, Some(kind), preset.id());
                        is_strong = worker.as_ref().is_some_and(|(_, strong)| *strong);
                        TeamSuggestionAction::AddRole {
                            preset,
                            worker: worker.map(|(worker, _)| worker),
                        }
                    }
                    // The person took the kind off its preset role: another role with members
                    // could cover it too.
                    Some(preset_role) => match self.role_to_widen(kind) {
                        Some(role) => TeamSuggestionAction::AddKind {
                            role: role.id.clone(),
                            kind,
                        },
                        None => TeamSuggestionAction::OpenLineup {
                            role: Some(preset_role.id.clone()),
                        },
                    },
                }
            }
            (None, None) => TeamSuggestionAction::OpenLineup { role: None },
        };
        let waits_in = match &action {
            TeamSuggestionAction::AddMember { role, .. }
            | TeamSuggestionAction::AddKind { role, .. }
            | TeamSuggestionAction::OpenLineup { role: Some(role) } => role.clone(),
            TeamSuggestionAction::AddRole { preset, .. } => preset.id().to_owned(),
            TeamSuggestionAction::AllowBorrowing
            | TeamSuggestionAction::OpenLineup { role: None } => {
                self.fallback_role(kind, from_role)
            }
        };
        // Nobody to offer who is strong at the kind, and a member of another role could do it
        // were borrowing allowed: allowing it is the card.
        let offers_nobody_able = match &action {
            TeamSuggestionAction::OpenLineup { .. } => true,
            TeamSuggestionAction::AddMember { .. } | TeamSuggestionAction::AddRole { .. } => {
                !is_strong
            }
            TeamSuggestionAction::AddKind { .. } | TeamSuggestionAction::AllowBorrowing => false,
        };
        let action = match kind {
            Some(kind)
                if offers_nobody_able
                    && !team.dispatch.allow_borrowing
                    && self.could_lend(kind, eligibility, ask) =>
            {
                TeamSuggestionAction::AllowBorrowing
            }
            _ => action,
        };
        (waits_in, action)
    }

    /// The role with members that covers a kind related to `kind`, closest first, else the
    /// first role with members.
    fn role_to_widen(&self, kind: WorkKind) -> Option<&TeamRole> {
        let has_members = |role: &TeamRole| role.id != LEAD_ROLE && !role.members.is_empty();
        kind.related()
            .iter()
            .find_map(|related| {
                covering(self.team, *related, has_members)
                    .into_iter()
                    .next()
            })
            .or_else(|| self.team.roles.iter().find(|role| has_members(role)))
    }

    /// A role for a task to wait in when the card names none.
    fn fallback_role(&self, kind: Option<WorkKind>, from_role: Option<&str>) -> String {
        from_role
            .map(str::to_owned)
            .or_else(|| {
                self.team
                    .roles
                    .iter()
                    .find(|role| role.id != LEAD_ROLE)
                    .map(|role| role.id.clone())
            })
            .unwrap_or_else(|| preset_of(kind.unwrap_or(WorkKind::Chores)).id().to_owned())
    }

    /// Whom the card offers for `role` (which may not exist yet): those on this computer able
    /// to do the kind (strong at it, or by their record), running the engine the task asks for
    /// and building for its platform; those not yet in the role first, then the better
    /// platform part, then the better cost for the team and the task, then by name. Nobody
    /// able, or no kind: the first account not in the role, else the first such agent, that
    /// runs the engine and builds for the platform. With whether it can do the kind.
    pub(in crate::team) fn pick_worker(
        &self,
        ask: &RouteAsk<'_>,
        kind: Option<WorkKind>,
        role: &str,
    ) -> Option<(TeamMemberName, bool)> {
        let wanted = Needs::of(ask.work);
        let size = ask.work.and_then(|work| work.size).unwrap_or_default();
        let members: Vec<&TeamMemberRef> = self
            .team
            .roles
            .iter()
            .filter(|found| found.id == role)
            .flat_map(|found| found.members.iter().map(|member| &member.worker))
            .collect();
        let is_in_role = |profile: &TeamWorkerProfile| members.contains(&&profile.worker);
        let anyone = TeamEligibility::default();
        let eligibility = ask.eligibility.unwrap_or(&anyone);
        // Runs the engine the task asks for, builds for its platform, and is one its
        // eligibility allows.
        let runs = |profile: &&TeamWorkerProfile| {
            wanted.engine.is_none_or(|engine| profile.engine == engine)
                && super::platform::serves(wanted.platform, &profile.platforms)
                && allows(eligibility, profile)
        };
        let platform_part = |profile: &TeamWorkerProfile| {
            super::platform::part(wanted.platform, profile.runs_on, &profile.platforms).0
        };
        let named = |profile: &TeamWorkerProfile| TeamMemberName {
            worker: profile.worker.clone(),
            name: profile.name.clone(),
        };
        if let Some(kind) = kind {
            let preference = self.team.dispatch.cost;
            let strong = self
                .profiles
                .iter()
                .filter(runs)
                .filter(|profile| profile_can_do(self.world, profile, kind))
                .min_by_key(|profile| {
                    (
                        is_in_role(profile),
                        Reverse(platform_part(profile)),
                        Reverse(cost(preference, size, profile.cost)),
                        profile.name.clone(),
                    )
                });
            if let Some(profile) = strong {
                return Some((named(profile), true));
            }
        }
        let first = |is_account: bool| {
            self.profiles.iter().filter(runs).find(|profile| {
                matches!(profile.worker, TeamMemberRef::Account(_)) == is_account
                    && !is_in_role(profile)
            })
        };
        first(true)
            .or_else(|| first(false))
            .map(|profile| (named(profile), false))
    }
}

/// Whether `eligibility` allows the worker of `profile`, by name or by the kind of worker its
/// engine makes it (a program of no known engine counts as either kind of other program).
fn allows(eligibility: &TeamEligibility, profile: &TeamWorkerProfile) -> bool {
    use cm_proto::TeamWorkerKind as Kind;
    if eligibility.is_anyone() {
        return true;
    }
    match &profile.worker {
        TeamMemberRef::Account(account) => {
            eligibility.accounts.contains(account) || eligibility.kinds.contains(&Kind::Account)
        }
        TeamMemberRef::Agent(agent) => {
            let kinds: &[Kind] = match profile.engine {
                cm_proto::WorkerEngine::Claude => &[Kind::ClaudeCode],
                cm_proto::WorkerEngine::Codex => &[Kind::Codex],
                cm_proto::WorkerEngine::Gemini => &[Kind::Gemini],
                cm_proto::WorkerEngine::Antigravity => &[Kind::Antigravity],
                cm_proto::WorkerEngine::Other => &[Kind::Custom, Kind::Cli],
            };
            eligibility.agents.contains(agent)
                || kinds.iter().any(|kind| eligibility.kinds.contains(kind))
        }
    }
}
