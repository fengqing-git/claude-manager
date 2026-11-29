//! Scheduling a task handed to a role of a team (`docs/role-teams.md`〈排程與換人〉).
//!
//! The member comes from the task's role, its eligibility only narrowing the role's members.
//! A member takes a task while this assignment runs fewer than its concurrency **and** the
//! account's own `task_limit` (everything it runs, every team and role, old tasks and
//! sub-sessions counted) or the agent's `concurrency` has room. A new task goes to the member
//! with room that runs the fewest of this role, then the one with the most usage left (ten
//! points a step), then the first in the role's order.
//!
//! A task a member has worked on stays with it, unless the member leaves it: it was paused by
//! the person (held), taken out of the role, signed out, reached its weekly limit, or its
//! 5-hour limit where the role (or team) switches on those, or the task was moved off it
//! (`avoid`: `team.reassign`, failed runs, a limit an agent reported). Then the next member
//! after it in the role's order (going round) takes the task, in the same worktree and branch;
//! from one account to another in the same conversation. The member it leaves is tried last:
//! once nobody else can take it now (or, moved off it by a person, once nobody else fits it).
//! While nobody can, the task waits, saying for whom and until when.

use std::collections::{HashMap, HashSet};

use cm_model::InstanceId;
use cm_proto::{
    HostAgentKind, Team as RoleTeam, TeamDispatchPolicy, TeamFallbackStep, TeamHandoverCause,
    TeamJobState, TeamMemberName, TeamMemberRef, TeamQuotaWindow, TeamRestReason, TeamWaitReason,
    TeamWaiting, TeamWorker,
};
use jiff::Timestamp;

use super::super::board::{Board, Entry};
use super::super::dispatch::score::Scored;
use super::super::finish::worker_key;
use super::super::note::Note;
use super::super::roles::place::QueueKey;
pub(in crate::team) use super::pick::fits as fits_worker;
pub(in crate::team) use super::pick::widened;
use super::pick::{fits, worker_kind};
use super::plan::{AgentSlot, Considered, Handover, Plan, Planned, WorkerKey, World, dependencies};
pub(in crate::team) use super::said::{
    BORROWED_WAIT, CAPABLE_WAIT, REROUTE_AFTER, Said, is_borrowed, pinned_member, placement_mut,
};
pub(in crate::team) use super::tally::{NotFree, Tally, WorkerRoom, room_of};

/// A team as the scheduler sees it.
#[derive(Debug, Clone, Default)]
pub(in crate::team) struct TeamView {
    pub(in crate::team) factory_running: bool,
    pub(in crate::team) roles: HashMap<String, RoleView>,
    /// New runs the team may still start this minute.
    pub(in crate::team) starts_left: usize,
    /// Its accounts, 監工 first, for the one that makes an agent's worktree
    /// (`roles::git_account`).
    pub(in crate::team) accounts: Vec<InstanceId>,
    /// How its work is routed and scored (`docs/team-dispatch.md`).
    pub(in crate::team) policy: TeamDispatchPolicy,
    /// Its task runs used its hours today: none starts before this (the next local midnight).
    pub(in crate::team) budget_until: Option<Timestamp>,
}

#[derive(Debug, Clone, Default)]
pub(in crate::team) struct RoleView {
    /// In the role's order (換人順序).
    pub(in crate::team) members: Vec<MemberSlot>,
    /// A 5-hour limit hands the task over instead of waiting (the role's rule, else the
    /// team's).
    pub(in crate::team) five_hour_switches: bool,
    pub(in crate::team) failures_switch: bool,
    pub(in crate::team) failures_before_switch: u8,
    /// The model its tasks use unless the task or the assignment names one.
    pub(in crate::team) model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct MemberSlot {
    pub(in crate::team) key: WorkerKey,
    pub(in crate::team) name: String,
    /// Tasks of this role it runs at once.
    pub(in crate::team) concurrency: usize,
    /// The model this assignment's runs start on, whatever the task asks for.
    pub(in crate::team) model: Option<String>,
}

/// Starts a team may make in a minute: the sum of every assignment's concurrency, at least
/// 10 and at most 1,000 (`docs/role-teams.md`〈容量〉).
pub(in crate::team) const MIN_STARTS_PER_MINUTE: usize = 10;
pub(in crate::team) const MAX_STARTS_PER_MINUTE: usize = 1_000;

impl TeamView {
    /// The view of `team`, before what this minute's starts took.
    pub(in crate::team) fn of(team: &RoleTeam) -> Self {
        let roles = team
            .roles
            .iter()
            .map(|role| {
                let view = RoleView {
                    members: role
                        .members
                        .iter()
                        .map(|member| MemberSlot {
                            key: (&member.worker).into(),
                            name: member.name.clone(),
                            concurrency: usize::try_from(member.concurrency.max(1))
                                .unwrap_or(usize::MAX),
                            model: member.model.clone(),
                        })
                        .collect(),
                    five_hour_switches: role
                        .rules
                        .five_hour_switches
                        .unwrap_or(team.rules.five_hour_switches),
                    failures_switch: role
                        .rules
                        .failures_switch
                        .unwrap_or(team.rules.failures_switch),
                    failures_before_switch: team.rules.failures_before_switch.max(1),
                    model: role.model.clone(),
                };
                (role.id.clone(), view)
            })
            .collect();
        Self {
            factory_running: team.factory_running,
            roles,
            starts_left: starts_per_minute(team),
            accounts: super::super::roles::git_account::team_accounts(team),
            policy: team.dispatch,
            budget_until: None,
        }
    }
}

/// See [`MIN_STARTS_PER_MINUTE`].
pub(in crate::team) fn starts_per_minute(team: &RoleTeam) -> usize {
    team.roles
        .iter()
        .flat_map(|role| &role.members)
        .map(|member| usize::try_from(member.concurrency).unwrap_or(usize::MAX))
        .fold(0, usize::saturating_add)
        .clamp(MIN_STARTS_PER_MINUTE, MAX_STARTS_PER_MINUTE)
}

impl RoleView {
    pub(in crate::team) fn position(&self, worker: &WorkerKey) -> Option<usize> {
        self.members.iter().position(|member| member.key == *worker)
    }
}

/// The member a task's work leaves this pass, why, and until when it could have it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Leaving {
    pub(in crate::team) worker: WorkerKey,
    /// `None` for `team.reassign`, whose history entry was kept then.
    pub(in crate::team) cause: Option<TeamHandoverCause>,
    /// When it is back, for a limit.
    pub(in crate::team) until: Option<(Timestamp, Option<TeamQuotaWindow>)>,
}

/// Whether the member on a task leaves it now, and why: in this order, taken out of the role,
/// paused by the person, signed out, past its weekly limit (for new work, close to it), past
/// its 5-hour limit where the role switches on those, or an agent that cannot run. A task the
/// scheduler or a person moved off its member (`avoid`) leaves that one.
pub(in crate::team) fn leaving(
    entry: &Entry,
    role: &RoleView,
    world: &World,
    is_fresh: bool,
) -> Option<Leaving> {
    if let Some(avoid) = &entry.avoid {
        return Some(Leaving {
            worker: avoid.clone(),
            cause: entry.avoid_cause,
            until: None,
        });
    }
    let worker = worker_key(entry)?;
    let leaves = |cause, until| {
        Some(Leaving {
            worker: worker.clone(),
            cause: Some(cause),
            until,
        })
    };
    if role.position(&worker).is_none() {
        return leaves(TeamHandoverCause::MemberRemoved, None);
    }
    if world.held.contains(&worker) {
        return leaves(TeamHandoverCause::MemberHeld, None);
    }
    match &worker {
        WorkerKey::Account(account) => {
            let Some(found) = world.accounts.get(account) else {
                return leaves(TeamHandoverCause::MemberRemoved, None);
            };
            if found.is_sign_in_ended {
                return leaves(TeamHandoverCause::SignInEnded, None);
            }
            let standing = world.quota.get(account)?;
            let limited = standing
                .limited
                .map(|(window, until)| (until, Some(window)));
            if super::plan::moves_away(standing, is_fresh, world.now) {
                let until = limited.or_else(|| {
                    standing
                        .nearly_full
                        .and_then(|(window, until)| until.map(|until| (until, Some(window))))
                });
                return leaves(TeamHandoverCause::WeeklyLimit, until);
            }
            match standing.limited {
                Some((TeamQuotaWindow::FiveHour, until)) if role.five_hour_switches => leaves(
                    TeamHandoverCause::FiveHourLimit,
                    Some((until, Some(TeamQuotaWindow::FiveHour))),
                ),
                _ => None,
            }
        }
        WorkerKey::Agent(agent) => match world.agents.get(agent) {
            None => leaves(TeamHandoverCause::MemberRemoved, None),
            Some(slot) if !slot.is_available => leaves(TeamHandoverCause::Unavailable, None),
            Some(_) => None,
        },
    }
}

/// Why a member cannot take a task this pass, when it otherwise fits.
enum Out {
    /// Back at a known time: a limit, or a rest after failed starts.
    Until(Timestamp, TeamRestReason, Option<TeamQuotaWindow>),
    /// Held for room in its Linux, its sign-in, or by the person: no known end.
    Held(TeamRestReason),
    /// An agent whose worktree no account of the team can make: none can change the folder.
    NoTeamAccount,
    /// Gone, or an agent that cannot run.
    Away,
}

/// Whether `member` could take `entry` now, apart from room; why not if it could not. Without
/// a task, whether it could take new work of the team now (borrowing it, `dispatch`).
fn standing_of(
    entry: Option<&Entry>,
    member: &MemberSlot,
    team: &TeamView,
    world: &World,
    tally: &Tally,
    is_fresh: bool,
) -> Result<Option<AgentSlot>, Out> {
    // Paused by the person: the task waits for it (or a new member), saying so.
    if world.held.contains(&member.key) {
        return Err(Out::Held(TeamRestReason::Held));
    }
    let is_handed_now = entry.is_some_and(|entry| entry.is_handed_now);
    match &member.key {
        WorkerKey::Account(account) => {
            let Some(found) = world.accounts.get(account) else {
                return Err(Out::Away);
            };
            if found.is_sign_in_ended {
                return Err(Out::Held(TeamRestReason::SignInEnded));
            }
            let standing = world.quota.get(account);
            if let Some((window, until)) = standing.and_then(|standing| standing.limited) {
                return Err(Out::Until(until, TeamRestReason::Quota, Some(window)));
            }
            let is_new_here = is_fresh || entry.and_then(worker_key).as_ref() != Some(&member.key);
            if is_new_here
                && let Some((window, resets_at)) =
                    standing.and_then(|standing| standing.nearly_full)
            {
                return Err(Out::Until(
                    resets_at.unwrap_or(world.now + NEARLY_FULL_RECHECK),
                    TeamRestReason::Quota,
                    Some(window),
                ));
            }
            let rest = world
                .resting
                .get(&member.key)
                .filter(|rest| !(is_handed_now && rest.reason == TeamRestReason::StartFailures));
            if let Some(rest) = rest {
                return Err(Out::Until(rest.until, rest.reason, rest.window));
            }
            let starting = tally.starting(*account);
            if let Some(reason) =
                super::health::room_hold(found.capacity, found.connections, starting)
            {
                return Err(Out::Held(reason));
            }
            Ok(None)
        }
        WorkerKey::Agent(agent) => {
            let Some(slot) = world.agents.get(agent) else {
                return Err(Out::Away);
            };
            if !slot.is_available {
                return Err(Out::Away);
            }
            // Git in an account of the team makes an agent's worktree: one must be able to
            // change the folder.
            if let Some(entry) = entry
                && git_account(entry, team, world).is_none()
            {
                return Err(Out::NoTeamAccount);
            }
            if world.agents_held {
                return Err(Out::Held(TeamRestReason::ConnectionsFull));
            }
            let rest = world
                .resting
                .get(&member.key)
                .filter(|rest| !(is_handed_now && rest.reason == TeamRestReason::StartFailures));
            if let Some(rest) = rest {
                return Err(Out::Until(rest.until, rest.reason, rest.window));
            }
            Ok(Some(slot.clone()))
        }
    }
}

/// Whether `member` could take new work of its team now, room aside: borrowing it
/// (`docs/team-dispatch.md`〈借調〉) passes the same conditions as a new task.
pub(in crate::team) fn may_take_new(
    member: &MemberSlot,
    team: &TeamView,
    world: &World,
    tally: &Tally,
) -> bool {
    standing_of(None, member, team, world, tally, true).is_ok()
}

/// The account of the team whose Linux runs git for `entry` when an agent does it, as
/// `roles::git_account` picks it.
pub(in crate::team) fn git_account(
    entry: &Entry,
    team: &TeamView,
    world: &World,
) -> Option<InstanceId> {
    let repository = entry
        .repository()
        .unwrap_or_else(|| std::path::PathBuf::from(&entry.job.folder));
    let goal_lead = entry
        .job
        .place
        .as_ref()
        .and_then(|place| place.goal.as_deref())
        .and_then(|goal| world.goal_leads.get(goal).copied());
    super::super::roles::git_account::pick(
        goal_lead,
        &team.accounts,
        |account| world.accounts.contains_key(&account),
        &world.folders,
        &repository,
    )
}

/// How long an account close to a limit whose reset is not known is passed over.
const NEARLY_FULL_RECHECK: jiff::SignedDuration = jiff::SignedDuration::from_mins(30);

/// One member that could take the task, with what decides between them.
pub(in crate::team) struct Candidate {
    pub(super) member: MemberSlot,
    pub(super) agent: Option<AgentSlot>,
    pub(super) position: usize,
    /// The member the task leaves: tried after everyone else.
    pub(super) is_left: bool,
    /// For a task with a kind: its score (`docs/team-dispatch.md`〈分數〉).
    pub(super) scored: Option<Scored>,
}

impl Candidate {
    pub(in crate::team) fn is_capable(&self) -> bool {
        self.scored
            .as_ref()
            .is_some_and(|scored| scored.facts.is_capable)
    }
}

/// Members of the role that fit a task but cannot take it now, and why.
#[derive(Default)]
struct Reasons {
    /// Back at a known time, by member position.
    back: Vec<(Timestamp, TeamRestReason, Option<TeamQuotaWindow>, usize)>,
    held: Vec<(TeamRestReason, usize)>,
    no_account: Vec<usize>,
    away: Vec<usize>,
}

/// Considers a waiting task of a role; see the module's description and
/// `docs/team-dispatch.md`〈挑人〉.
pub(super) fn consider(
    board: &mut Board,
    world: &World,
    tally: &Tally,
    id: &str,
    starts_left: &mut HashMap<QueueKey, usize>,
    plan: &mut Plan,
) -> Considered {
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    };
    let mut said = Said::of(entry);
    // It waits for the person to act on its suggestion card: it never starts meanwhile.
    if said.step == Some(TeamFallbackStep::NeedsOwner) {
        return wait(TeamWaitReason::NeedsOwner, None);
    }
    if entry.is_cleaning {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    }
    if let Some(waiting) = dependencies(board, entry) {
        return Considered::Wait(waiting);
    }
    // A task that would start without a worktree waits for those holding its areas.
    let starting: HashSet<String> = plan
        .starts
        .iter()
        .map(|planned| planned.job.clone())
        .collect();
    if let Some(waiting) = super::super::areas::area_wait(board, id, &starting) {
        board.not_ready(id);
        return Considered::Wait(waiting);
    }
    let Some((team_id, role_id)) = entry.role() else {
        return wait(TeamWaitReason::NoEligibleWorker, None);
    };
    let (team_id, role_id) = (team_id.to_owned(), role_id.to_owned());
    let Some(team) = world.teams.get(&team_id) else {
        return wait(TeamWaitReason::NoEligibleWorker, None);
    };
    // It could not start now anyway: its wait for a member able to do its kind counts from
    // when it can.
    if !team.factory_running {
        board.not_ready(id);
        return wait(TeamWaitReason::FactoryPaused, None);
    }
    // The team used its hours of task runs today: nothing starts until midnight, whatever it
    // is (`docs/team-dispatch.md`〈每天的工作時數〉).
    if let Some(until) = team.budget_until {
        board.not_ready(id);
        return Considered::Wait(TeamWaiting {
            reason: TeamWaitReason::BudgetReached,
            jobs: Vec::new(),
            until: Some(until),
            rest: None,
            window: None,
            worker: None,
        });
    }
    if team.policy.max_running.is_some_and(|cap| {
        tally.team_running(&team_id) >= usize::try_from(cap).unwrap_or(usize::MAX)
    }) {
        board.not_ready(id);
        return Considered::TeamFull;
    }
    let clock = world.clock();
    let Some(role) = team.roles.get(&role_id) else {
        return unplaced(board, world, id, &role_id, said.may_reroute(), clock);
    };
    if let Some(pinned) = said.pinned.clone()
        && role.position(&WorkerKey::from(&pinned.worker)).is_none()
    {
        // Its pinned member left the role: the pin goes, and Claude Manager places it again
        // as it would any task (`docs/team-dispatch.md`〈預設決定〉).
        if let Some(entry) = board.get_mut(id)
            && let Some(placement) = placement_mut(entry)
        {
            placement.is_pinned = false;
            if placement.step == TeamFallbackStep::Owner {
                placement.step = TeamFallbackStep::Role;
            }
            said = Said::of(entry);
        }
        plan.unpinned.push((id.to_owned(), pinned));
        plan.placed.push(id.to_owned());
    }
    let pinned_to = said
        .pinned
        .as_ref()
        .map(|pinned| WorkerKey::from(&pinned.worker));
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    };
    let previous = worker_key(entry);
    let is_fresh = entry.base.is_empty() || !entry.can_continue();
    let mut leaving = leaving(entry, role, world, is_fresh);
    // What its eligibility says among this role's members: names that are not, left out.
    let own = super::super::dispatch::kinds::eligibility_among(&entry.job.eligibility, |worker| {
        role.position(&WorkerKey::from(worker)).is_some()
    });
    let asked = entry.order.model.clone();
    let ties = super::choose::Ties::of(entry);
    let is_borrowed = said.step == Some(TeamFallbackStep::Borrowed);
    let can_do = |member: &MemberSlot| {
        said.kind.is_some_and(|kind| {
            super::super::dispatch::profile::ability(
                world,
                &member.key,
                member.model.as_deref(),
                role.model.as_deref(),
                asked.as_deref(),
            )
            .is_some_and(|ability| ability.can_do(kind))
        })
    };
    // Whether it could ever take the task with `eligibility`, as it is now: the person's pin,
    // else the eligibility, the task's engine and platform (not for one the person placed),
    // and only a member able to do its kind for a borrowed one.
    let needs = said.needs();
    let fits_with = |eligibility: &cm_proto::TeamEligibility, member: &MemberSlot| {
        if let Some(pinned) = &pinned_to {
            return member.key == *pinned;
        }
        let kind = super::super::dispatch::profile::agent_kind(world, &member.key);
        fits(eligibility, &member.key, kind)
            && needs.are_met_by(world, &member.key)
            && (!is_borrowed || can_do(member))
    };
    // A member that no longer fits it (an engine asked for since, a kind it lost) leaves it.
    if leaving.is_none()
        && let Some(previous) = &previous
        && let Some(member) = role.members.iter().find(|member| member.key == *previous)
        && !fits_with(&own, member)
    {
        leaving = Some(Leaving {
            worker: previous.clone(),
            cause: None,
            until: None,
        });
    }
    // A task its member worked on stays with it while the member can go on with it.
    let stays = previous.clone().filter(|_| leaving.is_none());
    if stays.is_some() && !is_fresh && entry.job.cleaned {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    }
    let eligibility = match &leaving {
        Some(leaving) => widened(&own, &leaving.worker),
        None => own,
    };
    let fits_ever = |member: &MemberSlot| fits_with(&eligibility, member);
    let has_someone = stays.is_some() || role.members.iter().any(&fits_ever);
    if !has_someone {
        return unplaced(board, world, id, &role_id, said.may_reroute(), clock);
    }
    let (ready, is_overdue) = {
        let waits = board.waits_mut(id);
        waits.unplaced = None;
        let ready = *waits.ready.get_or_insert(clock);
        // Lent to this role and not started for long: routed again rather than wait on.
        let is_overdue =
            is_borrowed && *waits.borrowed.get_or_insert(clock) + BORROWED_WAIT <= clock;
        (ready, is_overdue)
    };
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    };
    let left = leaving.as_ref().map(|leaving| &leaving.worker);
    let fits_task =
        |member: &MemberSlot| !entry.failed_members.contains(&member.key) && fits_ever(member);
    // A person moved it off its member (`team.reassign`, or to another role): that member
    // only while nobody else in the role fits it. Moved by Claude Manager, the member comes
    // last, once nobody else can take it now: a task never waits for a member it left when
    // that member is the only one who could have it.
    // Sent back too often (`docs/team-dispatch.md`〈逐級升級〉): like a person's move, it goes
    // back only once nobody else in the role fits it.
    let is_moved_by_person = entry.avoid.is_some()
        && matches!(entry.avoid_cause, None | Some(TeamHandoverCause::Escalated));
    let keeps_out_left = is_moved_by_person
        && role
            .members
            .iter()
            .any(|member| Some(&member.key) != left && fits_task(member));
    let mut candidates = Vec::new();
    let mut reasons = Reasons::default();
    let mut has_seen_left = false;
    for (position, member) in role.members.iter().enumerate() {
        if stays.as_ref().is_some_and(|stays| *stays != member.key) {
            continue;
        }
        let is_left = left == Some(&member.key);
        if (is_left && keeps_out_left) || !fits_task(member) {
            continue;
        }
        has_seen_left |= is_left;
        match standing_of(Some(entry), member, team, world, tally, is_fresh) {
            Ok(agent) => candidates.push(Candidate {
                member: member.clone(),
                agent,
                position,
                is_left,
                scored: None,
            }),
            Err(Out::Until(until, reason, window)) => {
                reasons.back.push((until, reason, window, position));
            }
            Err(Out::Held(reason)) => reasons.held.push((reason, position)),
            Err(Out::NoTeamAccount) => reasons.no_account.push(position),
            Err(Out::Away) => reasons.away.push(position),
        }
    }
    // The member it leaves for a limit is one more that comes back, when its own standing
    // was not read above.
    if !has_seen_left
        && pinned_to.is_none()
        && let Some(Leaving {
            until: Some((until, window)),
            worker,
            ..
        }) = &leaving
        && let Some(position) = role.position(worker)
    {
        reasons
            .back
            .push((until.to_owned(), TeamRestReason::Quota, *window, position));
    }
    if candidates.is_empty() {
        let (considered, no_account) = nobody(world, reasons, &role.members);
        let agent = no_account.and_then(|position| role.members.get(position));
        note_no_account(board, id, agent);
        return match considered {
            Considered::Wait(waiting) if is_overdue => Considered::Reroute(waiting),
            considered => considered,
        };
    }
    let scoring = super::choose::Scoring {
        world,
        tally,
        team: &team_id,
        role_id: &role_id,
        role,
        policy: &team.policy,
        said: &said,
        asked: asked.as_deref(),
        ties: &ties,
    };
    if said.kind.is_some() {
        for candidate in &mut candidates {
            candidate.scored = Some(scoring.score(candidate));
        }
    }
    order(&mut candidates, &scoring, leaving.as_ref());
    if let Some(preferred) = said.preferred.as_ref()
        && let Some(index) = candidates
            .iter()
            .position(|candidate| candidate.member.key == *preferred && !candidate.is_left)
    {
        // The person handed it to this member: it goes first while it has not started.
        let preferred = candidates.remove(index);
        candidates.insert(0, preferred);
    }
    let free: Vec<usize> = (0..candidates.len())
        .filter(|index| {
            let candidate = &candidates[*index];
            tally
                .may_run_role(
                    &team_id,
                    &role_id,
                    &candidate.member,
                    &room_of(world, &candidate.member.key),
                    None,
                )
                .is_ok()
        })
        .collect();
    let Some(first_free) = free.first().copied() else {
        note_no_account(board, id, None);
        if is_overdue {
            return Considered::Reroute(TeamWaiting {
                reason: TeamWaitReason::WorkersBusy,
                jobs: Vec::new(),
                until: None,
                rest: None,
                window: None,
                worker: None,
            });
        }
        return Considered::RoleBusy(
            candidates
                .into_iter()
                .map(|candidate| candidate.member)
                .collect(),
        );
    };
    let is_preferred =
        |candidate: &Candidate| said.preferred.as_ref() == Some(&candidate.member.key);
    // The member the person handed it to; else the best free member able to do its kind; else
    // the best free one.
    let chosen = free
        .iter()
        .copied()
        .find(|index| is_preferred(&candidates[*index]))
        .or_else(|| {
            free.iter()
                .copied()
                .find(|index| candidates[*index].is_capable() && !candidates[*index].is_left)
        })
        .unwrap_or(first_free);
    // No free member can do its kind while one that can is busy: it waits a while for that
    // one, unless it is small or the person handed it to the free one.
    if said.size != cm_proto::TaskSize::Small
        && !candidates[chosen].is_capable()
        && !is_preferred(&candidates[chosen])
        && let Some(best) = candidates.iter().find(|candidate| candidate.is_capable())
    {
        let until = ready + CAPABLE_WAIT;
        if clock < until {
            return Considered::Wait(TeamWaiting {
                reason: TeamWaitReason::WorkersBusy,
                jobs: Vec::new(),
                until: Some(timestamp_at(world, clock, until)),
                rest: None,
                window: None,
                worker: Some(TeamMemberName {
                    worker: (&best.member.key).into(),
                    name: best.member.name.clone(),
                }),
            });
        }
    }
    let left_starts = starts_left
        .entry(QueueKey::Team(team_id.clone()))
        .or_insert(0);
    if *left_starts == 0 {
        return wait(TeamWaitReason::RateLimited, None);
    }
    *left_starts -= 1;
    let factors = scoring.factors(&candidates, chosen);
    let chosen = candidates.swap_remove(chosen);
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable, None);
    };
    let was = entry.job.state;
    // Work done so far, by someone else: it goes on in the same worktree and branch.
    let has_work = !entry.base.is_empty() || entry.session.is_some() || entry.task.is_some();
    let last = previous.clone().or_else(|| entry.avoid.clone());
    let handover = last
        .filter(|last| has_work && *last != chosen.member.key)
        .map(|last| Handover {
            from: TeamWorker {
                helper: match &last {
                    WorkerKey::Account(account) => Some(*account),
                    WorkerKey::Agent(_) => None,
                },
                agent: match &last {
                    WorkerKey::Agent(agent) => Some(agent.clone()),
                    WorkerKey::Account(_) => None,
                },
                name: entry.job.helper_name.clone(),
            },
            cause: leaving.as_ref().and_then(|leaving| leaving.cause),
        });
    // A conversation goes on only from one account to another.
    let is_fresh = is_fresh
        || (handover.is_some()
            && (entry.session.is_none()
                || matches!(chosen.member.key, WorkerKey::Agent(_))
                || matches!(last_kind(entry), Some(WorkerKey::Agent(_)))));
    let (slug, name) = match (&chosen.member.key, &chosen.agent) {
        (WorkerKey::Account(account), _) => world.accounts.get(account).map_or_else(
            || (account.to_string(), chosen.member.name.clone()),
            |found| (found.slug.clone(), found.name.clone()),
        ),
        (WorkerKey::Agent(agent), Some(slot)) => (
            super::super::naming::slug(&slot.name, agent),
            slot.name.clone(),
        ),
        (WorkerKey::Agent(agent), None) => (agent.clone(), chosen.member.name.clone()),
    };
    {
        let waits = board.waits_mut(id);
        waits.ready = None;
        waits.borrowed = None;
    }
    if let Some(entry) = board.get_mut(id) {
        entry.job.state = TeamJobState::Starting;
        match &chosen.member.key {
            WorkerKey::Account(account) => {
                entry.job.helper = Some(*account);
                entry.job.agent = None;
            }
            WorkerKey::Agent(agent) => {
                entry.job.helper = None;
                entry.job.agent = Some(agent.clone());
            }
        }
        // Where it went and why, for whoever reads it next (派工理由).
        if let Some(placement) = placement_mut(entry) {
            placement.worker = Some(TeamMemberName {
                worker: (&chosen.member.key).into(),
                name: chosen.member.name.clone(),
            });
            placement.factors = factors;
            plan.placed.push(id.to_owned());
        }
    }
    Considered::Start(Box::new(Planned {
        job: id.to_owned(),
        worker: chosen.member.key,
        name,
        slug,
        is_fresh,
        was,
        agent: chosen.agent,
        handover,
    }))
}

/// The time `at` on the scheduler's clock is, on the wall clock.
fn timestamp_at(world: &World, clock: tokio::time::Instant, at: tokio::time::Instant) -> Timestamp {
    let ahead = jiff::SignedDuration::try_from(at.saturating_duration_since(clock))
        .unwrap_or(jiff::SignedDuration::MAX);
    world.now.checked_add(ahead).unwrap_or(world.now)
}

/// Its role has nobody who could ever take the task (or is gone). One Claude Manager may move
/// goes to another role after [`REROUTE_AFTER`] (`docs/team-dispatch.md`〈重新遞補〉), saying
/// when; another waits as before.
fn unplaced(
    board: &mut Board,
    world: &World,
    id: &str,
    role: &str,
    may_reroute: bool,
    clock: tokio::time::Instant,
) -> Considered {
    if !may_reroute {
        return wait(TeamWaitReason::NoEligibleWorker, None);
    }
    let waits = board.waits_mut(id);
    let since = match &waits.unplaced {
        Some((was, since)) if was == role => *since,
        _ => {
            waits.unplaced = Some((role.to_owned(), clock));
            clock
        }
    };
    let due = since + REROUTE_AFTER;
    let waiting = TeamWaiting {
        reason: TeamWaitReason::RoleEmpty,
        jobs: Vec::new(),
        until: Some(timestamp_at(world, clock, due)),
        rest: None,
        window: None,
        worker: None,
    };
    if clock >= due {
        Considered::Reroute(waiting)
    } else {
        Considered::Wait(waiting)
    }
}

fn last_kind(entry: &Entry) -> Option<WorkerKey> {
    worker_key(entry).or_else(|| entry.avoid.clone())
}

fn wait(reason: TeamWaitReason, worker: Option<TeamMemberName>) -> Considered {
    Considered::Wait(TeamWaiting {
        reason,
        jobs: Vec::new(),
        until: None,
        rest: None,
        window: None,
        worker,
    })
}

/// Why nobody in the role takes the task now: the member back first, if one will be, then a
/// member held for room or its sign-in, then an agent no account of the team can make a
/// worktree for, then one paused or away; none at all fit otherwise. With that agent, when it
/// is the reason (its position).
fn nobody(world: &World, reasons: Reasons, members: &[MemberSlot]) -> (Considered, Option<usize>) {
    let named = |position: usize| {
        members.get(position).map(|member| TeamMemberName {
            worker: (&member.key).into(),
            name: member.name.clone(),
        })
    };
    let Reasons {
        back,
        held,
        no_account,
        away,
    } = reasons;
    if let Some((until, reason, window, position)) = back.into_iter().min_by_key(|back| back.0) {
        let waiting = TeamWaiting {
            reason: TeamWaitReason::WorkerResting,
            jobs: Vec::new(),
            until: Some(until),
            rest: Some(reason),
            window,
            worker: named(position),
        };
        return (Considered::Wait(waiting), None);
    }
    // Room that frees by itself first, memory (which the person can raise) before connections.
    let hold = [TeamRestReason::MemoryLow, TeamRestReason::ConnectionsFull]
        .into_iter()
        .find_map(|wanted| held.iter().find(|(reason, _)| *reason == wanted))
        .or_else(|| held.first());
    if let Some((reason, position)) = hold {
        let is_agent = members
            .get(*position)
            .is_some_and(|member| matches!(member.key, WorkerKey::Agent(_)));
        if *reason == TeamRestReason::ConnectionsFull && world.agents_held && is_agent {
            return (wait(TeamWaitReason::OpenFilesLimit, named(*position)), None);
        }
        let waiting = TeamWaiting {
            reason: TeamWaitReason::WorkerResting,
            jobs: Vec::new(),
            until: None,
            rest: Some(*reason),
            window: None,
            worker: named(*position),
        };
        return (Considered::Wait(waiting), None);
    }
    if let Some(position) = no_account.first() {
        return (
            wait(TeamWaitReason::WorkerUnavailable, named(*position)),
            Some(*position),
        );
    }
    if let Some(position) = away.first() {
        return (
            wait(TeamWaitReason::WorkerUnavailable, named(*position)),
            None,
        );
    }
    (wait(TeamWaitReason::NoEligibleWorker, None), None)
}

/// Says on the task, while it waits for it, that no account of the team can change the folder
/// an agent of its role works in; takes that back once it no longer does.
fn note_no_account(board: &mut Board, id: &str, agent: Option<&MemberSlot>) {
    let Some(entry) = board.get_mut(id) else {
        return;
    };
    let has_note = matches!(entry.note, Some(Note::NoTeamAccount { .. }));
    match agent {
        Some(agent) if !has_note => {
            let folder = entry
                .repository()
                .unwrap_or_else(|| std::path::PathBuf::from(&entry.job.folder));
            entry.note = Some(Note::NoTeamAccount {
                agent: agent.name.clone(),
                folder: super::super::folders::shown(&folder),
            });
        }
        None if has_note => entry.note = None,
        _ => {}
    }
}

/// Puts the candidates in the order they are tried. A new task with a kind: by score
/// (`docs/team-dispatch.md`〈排序與平手〉); without one, the fewest of this role running, then
/// the most usage left (ten points a step; an agent's estimated), then the role's order. A
/// handover: the members after the one it leaves in the role's order, going round (for a
/// task with a kind, those able to do it first when there are any), then the most usage
/// left, then the fewest running. The member it leaves comes last either way.
fn order(
    candidates: &mut [Candidate],
    scoring: &super::choose::Scoring<'_>,
    leaving: Option<&Leaving>,
) {
    let (tally, world, role) = (scoring.tally, scoring.world, scoring.role);
    let (team, role_id) = (scoring.team, scoring.role_id);
    let count = role.members.len().max(1);
    match leaving {
        Some(leaving) if leaving.cause == Some(TeamHandoverCause::Escalated) => {
            super::escalated::order(candidates, scoring, &leaving.worker);
        }
        Some(leaving) => {
            let after = role.position(&leaving.worker);
            let has_capable = candidates.iter().any(Candidate::is_capable);
            candidates.sort_by_key(|candidate| {
                let distance = match after {
                    Some(after) => (candidate.position + count - after - 1) % count,
                    None => candidate.position,
                };
                (
                    candidate.is_left,
                    has_capable && !candidate.is_capable(),
                    distance,
                    used(world, &candidate.member.key),
                    tally.assignment(team, role_id, &candidate.member.key),
                )
            });
        }
        None if scoring.said.kind.is_some() => candidates.sort_by_key(|candidate| {
            let scored = candidate.scored.as_ref();
            (
                candidate.is_left,
                scored.is_some_and(Scored::is_short),
                std::cmp::Reverse(scored.map_or(0, |scored| scored.total)),
                tally.assignment(team, role_id, &candidate.member.key),
                candidate.position,
                TeamMemberRef::from(&candidate.member.key).key(),
            )
        }),
        None => candidates.sort_by_key(|candidate| {
            (
                candidate.is_left,
                tally.assignment(team, role_id, &candidate.member.key),
                used(world, &candidate.member.key),
                candidate.position,
            )
        }),
    }
}

/// The fuller of an account's windows in tens of percent; for an agent, from its estimate
/// (`docs/team-dispatch.md`〈agent 的額度估計〉).
fn used(world: &World, worker: &WorkerKey) -> u8 {
    match worker {
        WorkerKey::Account(account) => {
            world
                .quota
                .get(account)
                .and_then(|standing| {
                    standing
                        .windows
                        .iter()
                        .filter_map(|reading| reading.used_percent)
                        .max()
                })
                .unwrap_or(0)
                / 10
        }
        WorkerKey::Agent(_) => super::choose::headroom(world, worker).used_tens(),
    }
}

/// Agents a member list names, for [`World::agents`].
pub(in crate::team) fn named_agents(teams: &[RoleTeam]) -> HashSet<String> {
    teams
        .iter()
        .flat_map(|team| &team.roles)
        .flat_map(|role| &role.members)
        .filter_map(|member| match &member.worker {
            TeamMemberRef::Agent(agent) => Some(agent.clone()),
            TeamMemberRef::Account(_) => None,
        })
        .collect()
}

/// An agent's kind as eligibility names kinds.
pub(in crate::team) fn kind_of(kind: HostAgentKind) -> cm_proto::TeamWorkerKind {
    worker_kind(kind)
}

#[cfg(test)]
#[path = "dispatch_tests.rs"]
mod dispatch_tests;
#[cfg(test)]
#[path = "phase2_tests.rs"]
mod phase2_tests;
#[cfg(test)]
#[path = "roles_tests.rs"]
mod tests;
