//! Step 3 of the fallback chain (`docs/team-dispatch.md`〈借調〉): a member of another role of
//! the same team, free now and able to do the kind, takes the task in its own role. Never one
//! whose role has work of its own waiting that it could take.

use cm_proto::{LEAD_ROLE, TeamEligibility, TeamFallbackStep, TeamMemberName, TeamRole, WorkKind};

use super::super::board::Entry;
use super::super::finish::worker_key;
use super::super::orders::is_waiting;
use super::super::scheduler::choose::{Scoring, Ties};
use super::super::scheduler::plan::{WorkerKey, dependencies};
use super::super::scheduler::roles::{MemberSlot, RoleView, Said, may_take_new, room_of};
use super::RouteAsk;
use super::kinds::{eligibility_in, rank};
use super::profile::{Needs, ability};
use super::route::Chain;

impl Chain<'_> {
    /// The member to lend for a task of `kind`, with its role: the highest score, then the
    /// earlier role, then the earlier member.
    pub(in crate::team) fn borrow(
        &self,
        ask: &RouteAsk<'_>,
        kind: WorkKind,
        eligibility: &TeamEligibility,
    ) -> Option<(String, TeamMemberName)> {
        let view = self.view()?;
        let wanted = Needs::of(ask.work);
        let said = Said {
            kind: Some(kind),
            size: ask.work.and_then(|work| work.size).unwrap_or_default(),
            engine: wanted.engine,
            platform: wanted.platform,
            ..Said::default()
        };
        let ties = Ties::default();
        let mut best: Option<(u32, usize, usize, String, TeamMemberName)> = None;
        for (order, role) in self.team.roles.iter().enumerate() {
            if !may_lend(role, kind) {
                continue;
            }
            let Some(role_view) = view.roles.get(&role.id) else {
                continue;
            };
            let eligibility = eligibility_in(eligibility, role);
            let scoring = Scoring {
                world: self.world,
                tally: self.tally,
                team: &self.team.id,
                role_id: &role.id,
                role: role_view,
                policy: &self.team.dispatch,
                said: &said,
                asked: ask.model,
                ties: &ties,
            };
            for (position, member) in role_view.members.iter().enumerate() {
                if !self.is_free(&role.id, role_view, member, kind, &eligibility, ask) {
                    continue;
                }
                let total = super::score::score(scoring.facts(member, position)).total;
                let is_better = best.as_ref().is_none_or(|(top, ..)| total > *top);
                if is_better {
                    best = Some((
                        total,
                        order,
                        position,
                        role.id.clone(),
                        TeamMemberName {
                            worker: (&member.key).into(),
                            name: member.name.clone(),
                        },
                    ));
                }
            }
        }
        let (.., role, member) = best?;
        self.lent
            .borrow_mut()
            .insert((role.clone(), WorkerKey::from(&member.worker)));
        Some((role, member))
    }

    /// Whether `member` of `role` could be lent a task of `kind` now: it fits the task, can do
    /// the kind, passes what any new task needs, has room, and its role has nothing of its own
    /// waiting that it could take.
    fn is_free(
        &self,
        role: &str,
        role_view: &RoleView,
        member: &MemberSlot,
        kind: WorkKind,
        eligibility: &TeamEligibility,
        ask: &RouteAsk<'_>,
    ) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        let wanted = Needs::of(ask.work);
        let can_do = ability(
            self.world,
            &member.key,
            member.model.as_deref(),
            role_view.model.as_deref(),
            ask.model,
        )
        .is_some_and(|ability| ability.can_do(kind));
        can_do
            && self.fits(&member.key, eligibility, wanted)
            && !self
                .lent
                .borrow()
                .contains(&(role.to_owned(), member.key.clone()))
            && may_take_new(member, view, self.world, self.tally)
            && self
                .tally
                .may_run_role(
                    &self.team.id,
                    role,
                    member,
                    &room_of(self.world, &member.key),
                    None,
                )
                .is_ok()
            && self
                .tally
                .assignment(&self.team.id, role, &member.key)
                .saturating_add(self.lent_waiting(role, member))
                < member.concurrency
            && !self.has_own_work(role, member)
    }

    /// The tasks lent to `role` for `member` that wait to start: they count as its load, so
    /// one free member is not lent more than it can take.
    fn lent_waiting(&self, role: &str, member: &MemberSlot) -> usize {
        self.board
            .entries()
            .filter(|entry| {
                entry.role() == Some((self.team.id.as_str(), role))
                    && is_waiting(entry.job.state)
                    && Said::of(entry).step == Some(TeamFallbackStep::Borrowed)
                    && entry
                        .job
                        .place
                        .as_ref()
                        .and_then(|place| place.placement.as_ref())
                        .and_then(|placement| placement.worker.as_ref())
                        .is_some_and(|worker| WorkerKey::from(&worker.worker) == member.key)
            })
            .count()
    }

    /// Whether `role` has a task of its own waiting that could start now and that `member`
    /// could take.
    fn has_own_work(&self, role: &str, member: &MemberSlot) -> bool {
        self.board.entries().any(|entry| {
            entry.role() == Some((self.team.id.as_str(), role))
                && is_waiting(entry.job.state)
                && !entry.is_cleaning
                && could_take(self, entry, member)
                && dependencies(self.board, entry).is_none()
        })
    }

    /// Whether any member of another role could ever be lent a task of `kind`, free or not:
    /// what a card offering to allow borrowing needs.
    pub(in crate::team) fn could_lend(
        &self,
        kind: WorkKind,
        eligibility: &TeamEligibility,
        ask: &RouteAsk<'_>,
    ) -> bool {
        let Some(view) = self.view() else {
            return false;
        };
        let wanted = Needs::of(ask.work);
        self.team
            .roles
            .iter()
            .filter(|role| may_lend(role, kind))
            .filter_map(|role| Some((role, view.roles.get(&role.id)?)))
            .any(|(role, role_view)| {
                let eligibility = eligibility_in(eligibility, role);
                role_view.members.iter().any(|member| {
                    self.fits(&member.key, &eligibility, wanted)
                        && ability(
                            self.world,
                            &member.key,
                            member.model.as_deref(),
                            role_view.model.as_deref(),
                            ask.model,
                        )
                        .is_some_and(|ability| ability.can_do(kind))
                })
            })
    }
}

/// A role whose members may be lent a task of `kind`: not 監工, and not one covering the kind
/// or a related kind (steps 1 and 2 would have taken it).
fn may_lend(role: &TeamRole, kind: WorkKind) -> bool {
    role.id != LEAD_ROLE
        && rank(role, kind).is_none()
        && kind
            .related()
            .iter()
            .all(|related| rank(role, *related).is_none())
}

/// Whether `member` could take `entry`, a task of its own role, were it free.
fn could_take(chain: &Chain<'_>, entry: &Entry, member: &MemberSlot) -> bool {
    let said = Said::of(entry);
    if matches!(
        said.step,
        Some(TeamFallbackStep::NeedsOwner | TeamFallbackStep::Borrowed)
    ) {
        return false;
    }
    if let Some(pinned) = &said.pinned {
        return WorkerKey::from(&pinned.worker) == member.key;
    }
    if worker_key(entry).is_some_and(|worker| worker != member.key) {
        return false;
    }
    !entry.failed_members.contains(&member.key)
        && chain.fits(&member.key, &entry.job.eligibility, said.needs())
}
