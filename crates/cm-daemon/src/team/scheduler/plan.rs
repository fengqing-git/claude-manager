//! One scheduling pass over the board, without waiting on anything: which waiting tasks start
//! on whom, why the others wait, and which running task yields to an urgent one. Everything
//! it needs from outside the board comes in a [`World`] read just before.
//!
//! Order: higher priority first; within a priority, the main account with the fewest tasks
//! running goes first (so one account's long queue does not starve another's), then the lower
//! rank (older, or moved up), then the id. A task already given to a worker waits for that
//! worker, unless its account reached a weekly limit or the task was handed over: then its
//! work goes on with someone else, in the same worktree. One never started goes to the
//! eligible worker with the fewest tasks and the most usage left, in the order the main
//! account lists them. An account close to a limit takes no new work, nor one that is signed
//! out, out of room for MCP connections or short of memory (`health`), whoever named it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use cm_model::InstanceId;
use cm_proto::{
    HostAgentKind, TeamHandoverCause, TeamJobState, TeamPriority, TeamRestReason, TeamWaitReason,
    TeamWaiting, TeamWorker,
};
use cm_store::FolderRecord;
use jiff::Timestamp;

use super::super::board::{Board, Entry, Worker, is_active};
use super::super::dispatch::profile::Profiles;
use super::super::dispatch::quota::Headroom;
use super::super::finish::worker_key;
use super::super::limits::{Caps, Limit};
use super::super::linux::LinuxCapacity;
use super::super::orders::is_waiting;
use super::super::quota::Standing;
use super::super::roles::place::QueueKey;
pub(in crate::team) use super::health::Connections;
use super::pick::{Candidate, Leaving, Picked, candidates, victim};
use super::rest::Rest;

/// Who may take work, keyed the same for every main account.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::team) enum WorkerKey {
    Account(InstanceId),
    Agent(String),
}

/// What the pass knows besides the board.
#[derive(Debug, Default)]
pub(in crate::team) struct World {
    pub(in crate::team) leaders: HashMap<InstanceId, Leader>,
    pub(in crate::team) accounts: HashMap<InstanceId, Account>,
    pub(in crate::team) folders: Vec<FolderRecord>,
    /// Workers that take no new tasks for now: after failed starts, or an agent out of
    /// quota. Accounts' usage is in `quota`.
    pub(in crate::team) resting: HashMap<WorkerKey, Rest>,
    /// What each account has left of its usage.
    pub(in crate::team) quota: HashMap<InstanceId, Standing>,
    /// This Mac is close to its limit of open files: agents on it start nothing new.
    pub(in crate::team) agents_held: bool,
    /// When the pass runs.
    pub(in crate::team) now: Timestamp,
    /// Role-based teams with waiting tasks, by id.
    pub(in crate::team) teams: HashMap<String, super::roles::TeamView>,
    /// Registered agents that are members of a role somewhere, by id.
    pub(in crate::team) agents: HashMap<String, AgentSlot>,
    /// Members the person paused (暫停這位成員), in every team.
    pub(in crate::team) held: HashSet<WorkerKey>,
    /// The 監工 account each goal of a task on the board runs on now, or last did.
    pub(in crate::team) goal_leads: HashMap<String, InstanceId>,
    /// Every worker's profile (`teams.profiles`), for routing and scoring tasks with a kind.
    pub(in crate::team) profiles: Profiles,
    /// Agents' usage left as estimated from their recent limits, by id; one missing is
    /// unknown.
    pub(in crate::team) headroom: HashMap<String, Headroom>,
    /// Every worker's records (`docs/team-dispatch.md`〈成績〉), for scoring and who can do a
    /// kind.
    pub(in crate::team) outcomes: super::super::dispatch::profile::Records,
    /// The scheduler's clock when the pass runs, for the waits dispatch keeps in memory;
    /// `None` reads it then.
    pub(in crate::team) clock: Option<tokio::time::Instant>,
}

impl World {
    /// [`World::clock`], or now.
    pub(in crate::team) fn clock(&self) -> tokio::time::Instant {
        self.clock.unwrap_or_else(tokio::time::Instant::now)
    }

    /// The accounts that take no run now, and why (`health`): as the pass sees them.
    pub(in crate::team) fn holds(&self, board: &Board) -> HashMap<InstanceId, TeamRestReason> {
        self.accounts
            .iter()
            .filter_map(|(id, account)| {
                super::health::hold_of(account, super::health::starting(board, *id))
                    .map(|reason| (*id, reason))
            })
            .collect()
    }
}

/// One main account with waiting tasks.
#[derive(Debug, Clone)]
pub(in crate::team) struct Leader {
    /// Collaboration is on with someone listed.
    pub(in crate::team) is_on: bool,
    pub(in crate::team) factory_running: bool,
    /// Listed accounts that still exist, in the user's order.
    pub(in crate::team) helpers: Vec<InstanceId>,
    /// Listed agents that are still registered, in the user's order.
    pub(in crate::team) agents: Vec<AgentSlot>,
    pub(in crate::team) caps: Caps,
    pub(in crate::team) sub_sessions: usize,
    /// New runs it may still start this minute.
    pub(in crate::team) starts_left: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct AgentSlot {
    pub(in crate::team) id: String,
    pub(in crate::team) name: String,
    pub(in crate::team) kind: HostAgentKind,
    /// The model and effort the user set for it, for tasks that name none.
    pub(in crate::team) model: Option<String>,
    pub(in crate::team) effort: Option<String>,
    pub(in crate::team) concurrency: usize,
    /// Its program is there and nothing blocks it.
    pub(in crate::team) is_available: bool,
}

/// An account that may work on tasks.
#[derive(Debug, Clone)]
pub(in crate::team) struct Account {
    pub(in crate::team) name: String,
    /// For branch names.
    pub(in crate::team) slug: String,
    pub(in crate::team) limit: Limit,
    pub(in crate::team) sub_sessions: usize,
    /// Claude Code there was signed out: it takes nothing until signed in again.
    pub(in crate::team) is_sign_in_ended: bool,
    /// Its MCP connections, which must leave room for one more session.
    pub(in crate::team) connections: Connections,
    /// What its running Linux has left, when it was asked: room for one more session too.
    pub(in crate::team) capacity: Option<LinuxCapacity>,
}

/// A task the pass gives to a worker; it is `starting` on the board already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Planned {
    pub(in crate::team) job: String,
    pub(in crate::team) worker: WorkerKey,
    pub(in crate::team) name: String,
    pub(in crate::team) slug: String,
    /// A new worktree and conversation; otherwise it goes on in its own.
    pub(in crate::team) is_fresh: bool,
    /// What it was before the pass.
    pub(in crate::team) was: TeamJobState,
    /// For an agent: its kind and the defaults the user set.
    pub(in crate::team) agent: Option<AgentSlot>,
    /// Its work goes on with a worker other than the one that did it so far.
    pub(in crate::team) handover: Option<Handover>,
}

/// A task's work going from one worker to another, in the same worktree and branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Handover {
    pub(in crate::team) from: TeamWorker,
    /// Why, when Claude Manager decided it (a weekly limit); `None` for `team.reassign`,
    /// whose history entry was kept then.
    pub(in crate::team) cause: Option<TeamHandoverCause>,
}

#[derive(Debug, Default)]
pub(in crate::team) struct Plan {
    pub(in crate::team) starts: Vec<Planned>,
    /// Running tasks asked to pause for an urgent one: `(running, urgent)`.
    pub(in crate::team) yields: Vec<(String, String)>,
    /// Tasks whose `waiting` changed, to tell clients.
    pub(in crate::team) changed: Vec<String>,
    /// Team tasks whose role had nobody who could take them for long enough: routed again
    /// after the pass (`docs/team-dispatch.md`〈重新遞補〉).
    pub(in crate::team) reroute: Vec<String>,
    /// Team tasks whose placement changed in the pass (the member it starts on, a pin
    /// dropped): kept after the pass.
    pub(in crate::team) placed: Vec<String>,
    /// Tasks whose pinned member left their role, with that member: the feed says so.
    pub(in crate::team) unpinned: Vec<(String, cm_proto::TeamMemberName)>,
}

pub(in crate::team) fn plan(board: &mut Board, world: &World) -> Plan {
    let mut plan = Plan::default();
    let mut running: HashMap<QueueKey, usize> = HashMap::new();
    for entry in board.entries() {
        if is_active(entry.job.state) {
            *running.entry(QueueKey::of(&entry.job)).or_default() += 1;
        }
    }
    let mut starts_left: HashMap<QueueKey, usize> = world
        .leaders
        .iter()
        .map(|(leader, view)| (QueueKey::Leader(*leader), view.starts_left))
        .chain(
            world
                .teams
                .iter()
                .map(|(team, view)| (QueueKey::Team(team.clone()), view.starts_left)),
        )
        .collect();
    // (leader, worker) pairs found full in this pass: nothing frees up until it ends.
    let mut full: HashSet<(InstanceId, WorkerKey)> = HashSet::new();
    let mut tally = super::tally::Tally::of(board);
    for priority in [
        TeamPriority::Urgent,
        TeamPriority::High,
        TeamPriority::Normal,
        TeamPriority::Low,
    ] {
        let mut queues = queues(board, priority);
        while let Some(id) = next(&mut queues, &running) {
            let (queue, is_role) = match board.get(&id) {
                Some(entry) => (QueueKey::of(&entry.job), entry.role().is_some()),
                None => continue,
            };
            // The only note a pass writes says no account can make an agent's worktree.
            let noted = |entry: &Entry| {
                matches!(
                    entry.note,
                    Some(super::super::note::Note::NoTeamAccount { .. })
                )
            };
            let was_noted = board.get(&id).is_some_and(noted);
            let outcome = if is_role {
                super::roles::consider(board, world, &tally, &id, &mut starts_left, &mut plan)
            } else {
                consider(board, world, &id, &mut starts_left, &mut full)
            };
            let victim = match &outcome {
                Considered::Busy(candidates) if priority == TeamPriority::Urgent => {
                    victim(board, &id, candidates)
                }
                Considered::RoleBusy(candidates) if priority == TeamPriority::Urgent => {
                    super::urgent::victim(board, world, &tally, &id, candidates, &starts_left)
                }
                Considered::TeamFull if priority == TeamPriority::Urgent => {
                    super::urgent::team_victim(board, &tally, &id, &starts_left)
                }
                _ => None,
            };
            if let Some(victim) = victim {
                if let Some(entry) = board.get_mut(&victim) {
                    entry.yielding_to = Some(id.clone());
                }
                tally.yields(&victim, &id);
                plan.yields.push((victim, id.clone()));
            }
            let waiting = match outcome {
                Considered::Start(planned) => {
                    *running.entry(queue).or_default() += 1;
                    if let Some(entry) = board.get(&id) {
                        tally.started(entry);
                    }
                    plan.starts.push(*planned);
                    None
                }
                Considered::Wait(waiting) => Some(waiting),
                Considered::Reroute(waiting) => {
                    plan.reroute.push(id.clone());
                    Some(waiting)
                }
                Considered::TeamFull => Some(TeamWaiting {
                    reason: TeamWaitReason::TeamFull,
                    jobs: tally.yielding_to(&id).to_vec(),
                    until: None,
                    rest: None,
                    window: None,
                    worker: None,
                }),
                // The run that pauses for it, while one does.
                Considered::Busy(_) | Considered::RoleBusy(_) => Some(TeamWaiting {
                    reason: TeamWaitReason::WorkersBusy,
                    jobs: tally.yielding_to(&id).to_vec(),
                    until: None,
                    rest: None,
                    window: None,
                    worker: board.get(&id).and_then(super::roles::pinned_member),
                }),
            };
            if let Some(entry) = board.get_mut(&id)
                && (entry.job.waiting != waiting || was_noted != noted(entry))
            {
                entry.job.waiting = waiting;
                plan.changed.push(id);
            }
        }
    }
    plan
}

pub(super) enum Considered {
    Start(Box<Planned>),
    Wait(TeamWaiting),
    /// Its role had nobody who could take it for long enough: it is routed again.
    Reroute(TeamWaiting),
    /// Its team runs as many tasks as its `maxRunning` allows.
    TeamFull,
    /// Every eligible worker is full; these could take it once one has room.
    Busy(Vec<Candidate>),
    /// Every member of its role that could take a task of a team is full: these.
    RoleBusy(Vec<super::roles::MemberSlot>),
}

fn wait(reason: TeamWaitReason) -> Considered {
    Considered::Wait(TeamWaiting {
        reason,
        jobs: Vec::new(),
        until: None,
        rest: None,
        window: None,
        worker: None,
    })
}

/// Where a waiting task stands in its queue: a team's task lent to another role after the
/// role's own (`docs/team-dispatch.md`〈借調〉), then by rank, then by id.
type Rank = (bool, i64, String);

/// Each queue's waiting tasks of one priority (a main account's old tasks, a team's), in
/// rank order, with their ranks.
fn queues(board: &Board, priority: TeamPriority) -> BTreeMap<QueueKey, VecDeque<Rank>> {
    let mut waiting: Vec<(Rank, QueueKey)> = board
        .entries()
        .filter(|entry| is_waiting(entry.job.state) && entry.job.priority == priority)
        .map(|entry| {
            (
                (
                    super::roles::is_borrowed(entry),
                    entry.job.rank,
                    entry.job.id.clone(),
                ),
                QueueKey::of(&entry.job),
            )
        })
        .collect();
    waiting.sort();
    let mut queues: BTreeMap<QueueKey, VecDeque<Rank>> = BTreeMap::new();
    for (rank, queue) in waiting {
        queues.entry(queue).or_default().push_back(rank);
    }
    queues
}

/// The head of the queue with the fewest tasks running; between those, the head with the
/// lower rank, then the lower id.
fn next(
    queues: &mut BTreeMap<QueueKey, VecDeque<Rank>>,
    running: &HashMap<QueueKey, usize>,
) -> Option<String> {
    let queue = queues
        .iter()
        .filter_map(|(queue, waiting)| {
            let head = waiting.front()?;
            Some((
                (running.get(queue).copied().unwrap_or(0), head),
                queue.clone(),
            ))
        })
        .min_by(|(first, _), (second, _)| first.cmp(second))
        .map(|(_, queue)| queue)?;
    queues.get_mut(&queue)?.pop_front().map(|(_, _, id)| id)
}

fn consider(
    board: &mut Board,
    world: &World,
    id: &str,
    starts_left: &mut HashMap<QueueKey, usize>,
    full: &mut HashSet<(InstanceId, WorkerKey)>,
) -> Considered {
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable);
    };
    // Its worktree is being removed (`team.clean`): nothing starts it meanwhile.
    if entry.is_cleaning {
        return wait(TeamWaitReason::WorkerUnavailable);
    }
    if let Some(waiting) = dependencies(board, entry) {
        return Considered::Wait(waiting);
    }
    consider_listed(board, world, id, starts_left, full)
}

/// Why a task waits for the tasks it depends on, if it does. Only an accepted dependency
/// counts, and one accepted in a goal once it is merged into the goal's integration branch
/// (`docs/team-dispatch.md`〈依賴等「合進去」〉). One gone from the board was not accepted: an
/// accepted one leaves its dependents' lists as it goes (`Board::forget_dependency`).
pub(in crate::team) fn dependencies(board: &Board, entry: &Entry) -> Option<TeamWaiting> {
    let mut unmet = Vec::new();
    let mut dropped = Vec::new();
    for dependency in &entry.job.depends_on {
        match board
            .get(dependency)
            .map(|other| (other.job.state, is_unmerged(other)))
        {
            Some((TeamJobState::Done, true)) => unmet.push(dependency.clone()),
            Some((TeamJobState::Done, false)) => {}
            Some((TeamJobState::Cancelled | TeamJobState::Failed, _)) | None => {
                dropped.push(dependency.clone());
            }
            Some(_) => unmet.push(dependency.clone()),
        }
    }
    if !dropped.is_empty() {
        return Some(TeamWaiting {
            reason: TeamWaitReason::DependencyDropped,
            jobs: dropped,
            until: None,
            rest: None,
            window: None,
            worker: None,
        });
    }
    (!unmet.is_empty()).then_some(TeamWaiting {
        reason: TeamWaitReason::Dependencies,
        jobs: unmet,
        until: None,
        rest: None,
        window: None,
        worker: None,
    })
}

/// Accepted, and still waiting to be merged into its goal's integration branch.
fn is_unmerged(entry: &Entry) -> bool {
    entry
        .job
        .place
        .as_ref()
        .and_then(|place| place.flow.merge.as_ref())
        .is_some_and(|merge| merge.state.is_pending())
}

/// A task of a main account's own queue (an old task, or one from before teams), once its
/// dependencies are met: one of the workers its main account lists takes it.
fn consider_listed(
    board: &mut Board,
    world: &World,
    id: &str,
    starts_left: &mut HashMap<QueueKey, usize>,
    full: &mut HashSet<(InstanceId, WorkerKey)>,
) -> Considered {
    let Some(entry) = board.get(id) else {
        return wait(TeamWaitReason::WorkerUnavailable);
    };
    let leader_id = entry.job.leader;
    let Some(leader) = world.leaders.get(&leader_id) else {
        return wait(TeamWaitReason::NoEligibleWorker);
    };
    if !leader.factory_running {
        return wait(TeamWaitReason::FactoryPaused);
    }
    if !leader.is_on {
        return wait(TeamWaitReason::NoEligibleWorker);
    }
    let is_pinned = entry.job.helper.is_some() || entry.job.agent.is_some();
    // Fresh: its worktree was never made, or nothing it did can be continued.
    let is_fresh = entry.base.is_empty() || !entry.can_continue();
    let previous = worker_key(entry);
    // Its account reached a weekly limit (or, for work not started yet, is about to): the
    // work goes on with someone else.
    let is_quota_move = match &previous {
        Some(WorkerKey::Account(account)) => world
            .quota
            .get(account)
            .is_some_and(|standing| moves_away(standing, is_fresh, world.now)),
        _ => false,
    };
    let leaving = match (&previous, &entry.avoid) {
        (Some(worker), _) if is_quota_move => Some(Leaving::Quota(worker.clone())),
        (_, Some(worker)) => Some(Leaving::Asked(worker.clone())),
        _ => None,
    };
    if is_pinned && leaving.is_none() && !is_fresh && entry.job.cleaned {
        return wait(TeamWaitReason::WorkerUnavailable);
    }
    let Picked {
        found: candidates,
        resting,
        held,
        are_agents_held,
    } = candidates(board, entry, leader, world, leaving.as_ref(), is_fresh);
    if candidates.is_empty() {
        // Only an agent could take it, and agents are held back: that says more than a rest.
        if are_agents_held {
            return wait(TeamWaitReason::OpenFilesLimit);
        }
        // Resting workers say when one may take it again: the first to be back.
        if let Some(rest) = resting.into_iter().min_by_key(|rest| rest.until) {
            return Considered::Wait(TeamWaiting {
                reason: TeamWaitReason::WorkerResting,
                jobs: Vec::new(),
                until: Some(rest.until),
                rest: Some(rest.reason),
                window: rest.window,
                worker: None,
            });
        }
        // Held accounts have no end to name: room that frees by itself goes before a sign-in,
        // memory (which the user can raise) before connections.
        let hold = [TeamRestReason::MemoryLow, TeamRestReason::ConnectionsFull]
            .into_iter()
            .find(|reason| held.contains(reason))
            .or_else(|| held.first().copied());
        if let Some(reason) = hold {
            return Considered::Wait(TeamWaiting {
                reason: TeamWaitReason::WorkerResting,
                jobs: Vec::new(),
                until: None,
                rest: Some(reason),
                window: None,
                worker: None,
            });
        }
        return wait(if is_pinned && leaving.is_none() {
            TeamWaitReason::WorkerUnavailable
        } else {
            TeamWaitReason::NoEligibleWorker
        });
    }
    let was = entry.job.state;
    let mut with_room = None;
    for candidate in &candidates {
        let pair = (leader_id, candidate.key.clone());
        if full.contains(&pair) {
            continue;
        }
        let worker = match &candidate.key {
            WorkerKey::Account(account) => Worker::Account(*account),
            WorkerKey::Agent(agent) => Worker::Agent(agent),
        };
        if board.may_run(leader_id, worker, &candidate.room).is_ok() {
            with_room = Some(candidate.clone());
            break;
        }
        full.insert(pair);
    }
    let Some(chosen) = with_room else {
        return Considered::Busy(candidates);
    };
    let left = starts_left.entry(QueueKey::Leader(leader_id)).or_insert(0);
    if *left == 0 {
        return wait(TeamWaitReason::RateLimited);
    }
    *left -= 1;
    // Work done so far, by someone else: it goes on in the same worktree and branch.
    let has_work = !entry.base.is_empty() || entry.session.is_some() || entry.task.is_some();
    let last = previous.clone().or_else(|| entry.avoid.clone());
    let handover = last
        .filter(|last| has_work && *last != chosen.key)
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
            cause: matches!(leaving, Some(Leaving::Quota(_)))
                .then_some(TeamHandoverCause::WeeklyLimit),
        });
    // A conversation goes on only from one account to another: an agent, or a task without
    // one, starts over in the same worktree with a handover brief.
    let is_fresh = is_fresh
        || (handover.is_some()
            && (entry.session.is_none()
                || matches!(chosen.key, WorkerKey::Agent(_))
                || matches!(
                    previous.as_ref().or(entry.avoid.as_ref()),
                    Some(WorkerKey::Agent(_))
                )));
    if let Some(entry) = board.get_mut(id) {
        entry.job.state = TeamJobState::Starting;
        // Counted against its worker from now on, for the rest of the pass.
        match &chosen.key {
            WorkerKey::Account(account) => {
                entry.job.helper = Some(*account);
                entry.job.agent = None;
            }
            WorkerKey::Agent(agent) => {
                entry.job.helper = None;
                entry.job.agent = Some(agent.clone());
            }
        }
    }
    Considered::Start(Box::new(Planned {
        job: id.to_owned(),
        worker: chosen.key,
        name: chosen.name,
        slug: chosen.slug,
        is_fresh,
        was,
        agent: chosen.agent,
        handover,
    }))
}

/// Whether a task leaves the account it was given to: a weekly limit not about to reset, or
/// for work not started yet, a weekly window about to run out.
pub(super) fn moves_away(standing: &Standing, is_fresh: bool, now: Timestamp) -> bool {
    if standing.hands_over(now) {
        return true;
    }
    is_fresh
        && standing.nearly_full.is_some_and(|(window, resets_at)| {
            window == cm_proto::TeamQuotaWindow::Weekly
                && resets_at.is_none_or(|resets_at| {
                    resets_at > now + super::super::quota::book::WEEKLY_WAIT
                })
        })
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod health_tests;
#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;
#[cfg(test)]
#[path = "named_tests.rs"]
mod named_tests;
#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
