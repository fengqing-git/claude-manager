//! Who may take a task in a scheduling pass, and which running task yields to an urgent one.

use std::path::PathBuf;

use cm_proto::{
    HostAgentKind, TeamEligibility, TeamJobState, TeamPriority, TeamRestReason, TeamWorkerKind,
};

use super::super::board::{Board, Entry, Room, Worker};
use super::super::finish::worker_key;
use super::super::folders::{check_leader_writes, shared_folder};
use super::super::limits::Limit;
use super::plan::{AgentSlot, Leader, WorkerKey, World};
use super::rest::Rest;

/// One candidate worker for a task.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    pub(super) key: WorkerKey,
    pub(super) name: String,
    pub(super) slug: String,
    pub(super) room: Room,
    pub(super) agent: Option<AgentSlot>,
}

/// Who may take a task this pass, and why the others that otherwise could not.
#[derive(Debug, Default)]
pub(super) struct Picked {
    pub(super) found: Vec<Candidate>,
    /// The rests of those that otherwise could, each with its end.
    pub(super) resting: Vec<Rest>,
    /// Why accounts that otherwise could take nothing now (`health`), without a known end.
    pub(super) held: Vec<TeamRestReason>,
    /// An agent that otherwise could is held back for this Mac's open files.
    pub(super) are_agents_held: bool,
}

/// The worker a task's work leaves this pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Leaving {
    /// Its account reached a weekly limit.
    Quota(WorkerKey),
    /// Someone handed it to another worker (`team.reassign`).
    Asked(WorkerKey),
}

impl Leaving {
    fn worker(&self) -> &WorkerKey {
        match self {
            Self::Quota(worker) | Self::Asked(worker) => worker,
        }
    }
}

/// Who may take the task now, the least busy and then the one with the most usage left first,
/// the rests of those that otherwise could, why accounts that otherwise could are held, and
/// whether an agent that otherwise could is held back because this Mac is close to its limit of
/// open files. A task given to a worker before stays with it while it can go on there, unless
/// it is `leaving` that worker: then anyone it fits takes it, its eligibility widened when it
/// named only that worker, and the worker itself only when no one else fits at all. An account
/// past a limit takes nothing; one close to a limit only goes on with its own work. One that is
/// signed out or out of room for connections takes nothing, even a task handed to it by name.
/// A task handed by name right now starts past its worker's rest after failed starts, and past
/// an agent's rest for its usage limit.
pub(super) fn candidates(
    board: &Board,
    entry: &Entry,
    leader: &Leader,
    world: &World,
    leaving: Option<&Leaving>,
    is_fresh: bool,
) -> Picked {
    let leader_id = entry.job.leader;
    let repository = entry
        .repository()
        .unwrap_or_else(|| PathBuf::from(&entry.job.folder));
    let folder = shared_folder(&repository, &world.folders, leader_id);
    let left = leaving.map(Leaving::worker);
    let eligibility = match left {
        Some(worker) => widened(&entry.job.eligibility, worker),
        None => entry.job.eligibility.clone(),
    };
    let wants = |key: &WorkerKey, kind: Option<HostAgentKind>| match (
        left,
        &entry.job.helper,
        &entry.job.agent,
    ) {
        (Some(_), _, _) | (None, None, None) => fits(&eligibility, key, kind),
        (None, Some(pinned), _) => *key == WorkerKey::Account(*pinned),
        (None, None, Some(pinned)) => *key == WorkerKey::Agent(pinned.clone()),
    };
    let leader_writes = folder.is_some_and(|folder| check_leader_writes(folder, leader_id).is_ok());
    // The worker it leaves stays out while anyone else it fits could work in the folder. An
    // account that does not see it, or only reads it, gets it as the task starts (`share`).
    let has_others = left.is_some_and(|left| {
        let accounts = leader
            .helpers
            .iter()
            .filter(|helper| world.accounts.contains_key(helper) && folder.is_some());
        let agents = leader
            .agents
            .iter()
            .filter(|agent| agent.is_available && leader_writes);
        accounts
            .map(|helper| (WorkerKey::Account(*helper), None))
            .chain(agents.map(|agent| (WorkerKey::Agent(agent.id.clone()), Some(agent.kind))))
            .any(|(key, kind)| key != *left && fits(&eligibility, &key, kind))
    });
    let is_left_out = |key: &WorkerKey| has_others && left == Some(key);
    let mut picked = Picked::default();
    let Picked {
        found,
        resting,
        held,
        are_agents_held,
    } = &mut picked;
    for helper in &leader.helpers {
        let key = WorkerKey::Account(*helper);
        let Some(account) = world.accounts.get(helper) else {
            continue;
        };
        if !wants(&key, None) || folder.is_none() {
            continue;
        }
        // Nothing would work there; only a person can end it.
        if account.is_sign_in_ended {
            held.push(TeamRestReason::SignInEnded);
            continue;
        }
        let standing = world.quota.get(helper);
        if let Some((window, until)) = standing.and_then(|standing| standing.limited) {
            // Waited for only when no one else can take it.
            resting.push(Rest {
                until,
                reason: TeamRestReason::Quota,
                window: Some(window),
            });
            continue;
        }
        if is_left_out(&key) {
            continue;
        }
        // Work that would be new to it: a task not started, or one someone else did.
        let is_new_here = is_fresh || worker_key(entry).as_ref() != Some(&key);
        if is_new_here
            && let Some((window, resets_at)) = standing.and_then(|standing| standing.nearly_full)
        {
            resting.push(Rest {
                until: resets_at.unwrap_or(world.now + NEARLY_FULL_RECHECK),
                reason: TeamRestReason::Quota,
                window: Some(window),
            });
            continue;
        }
        let rest = world
            .resting
            .get(&key)
            .filter(|rest| !(entry.is_handed_now && rest.reason == TeamRestReason::StartFailures));
        if let Some(rest) = rest {
            resting.push(*rest);
            continue;
        }
        // A session started now might get none of its tools, or run Linux out of memory.
        let starting = super::health::starting(board, *helper);
        if let Some(reason) =
            super::health::room_hold(account.capacity, account.connections, starting)
        {
            held.push(reason);
            continue;
        }
        found.push(Candidate {
            key,
            name: account.name.clone(),
            slug: account.slug.clone(),
            room: Room {
                caps: leader.caps,
                leader_sub_sessions: leader.sub_sessions,
                helper: account.limit,
                helper_sub_sessions: account.sub_sessions,
            },
            agent: None,
        });
    }
    for agent in &leader.agents {
        let key = WorkerKey::Agent(agent.id.clone());
        if !wants(&key, Some(agent.kind)) || !agent.is_available || !leader_writes {
            continue;
        }
        if is_left_out(&key) {
            continue;
        }
        if world.agents_held {
            *are_agents_held = true;
            continue;
        }
        // Handed to it by name just now: its usage limit is only what its last run said, and
        // a limit it is still at rests it again.
        let is_named = entry.job.agent.as_deref() == Some(agent.id.as_str());
        let rest = world.resting.get(&key).filter(|rest| {
            !(entry.is_handed_now && (is_named || rest.reason == TeamRestReason::StartFailures))
        });
        if let Some(rest) = rest {
            resting.push(*rest);
            continue;
        }
        found.push(Candidate {
            key,
            name: agent.name.clone(),
            slug: super::super::naming::slug(&agent.name, &agent.id),
            room: Room {
                caps: leader.caps,
                leader_sub_sessions: leader.sub_sessions,
                helper: Limit::Role(agent.concurrency),
                helper_sub_sessions: 0,
            },
            agent: Some(agent.clone()),
        });
    }
    // The least busy first, then the one with the most usage left; the user's order breaks
    // ties (a stable sort keeps it).
    found.sort_by_key(|candidate| match &candidate.key {
        WorkerKey::Account(account) => (board.active_helped_by(*account), used(world, *account)),
        WorkerKey::Agent(agent) => (board.active_for_agent(agent), 0),
    });
    picked
}

/// How long an account close to a limit whose reset is not known is passed over.
const NEARLY_FULL_RECHECK: jiff::SignedDuration = jiff::SignedDuration::from_mins(30);

/// The fuller of an account's windows, in tens of percent: readings a few points apart do not
/// reorder the user's list.
fn used(world: &World, account: cm_model::InstanceId) -> u8 {
    world
        .quota
        .get(&account)
        .map(|standing| {
            standing
                .windows
                .iter()
                .filter_map(|reading| reading.used_percent)
                .max()
                .unwrap_or(0)
                / 10
        })
        .unwrap_or(0)
}

/// `eligibility` without its naming only the worker the task leaves: anyone then.
pub(in crate::team) fn widened(eligibility: &TeamEligibility, left: &WorkerKey) -> TeamEligibility {
    let names_only = match left {
        WorkerKey::Account(account) => {
            eligibility.accounts == [*account]
                && eligibility.agents.is_empty()
                && eligibility.kinds.is_empty()
        }
        WorkerKey::Agent(agent) => {
            eligibility.agents.len() == 1
                && eligibility.agents[0] == *agent
                && eligibility.accounts.is_empty()
                && eligibility.kinds.is_empty()
        }
    };
    if names_only {
        TeamEligibility::default()
    } else {
        eligibility.clone()
    }
}

/// Whether a worker fits a task's eligibility.
pub(in crate::team) fn fits(
    eligibility: &TeamEligibility,
    key: &WorkerKey,
    kind: Option<HostAgentKind>,
) -> bool {
    if eligibility.is_anyone() {
        return true;
    }
    match key {
        WorkerKey::Account(account) => {
            eligibility.accounts.contains(account)
                || eligibility.kinds.contains(&TeamWorkerKind::Account)
        }
        WorkerKey::Agent(agent) => {
            eligibility.agents.contains(agent)
                || kind.is_some_and(|kind| eligibility.kinds.contains(&worker_kind(kind)))
        }
    }
}

pub(in crate::team) fn worker_kind(kind: HostAgentKind) -> TeamWorkerKind {
    match kind {
        HostAgentKind::Codex => TeamWorkerKind::Codex,
        HostAgentKind::ClaudeCode => TeamWorkerKind::ClaudeCode,
        HostAgentKind::Gemini => TeamWorkerKind::Gemini,
        HostAgentKind::Antigravity => TeamWorkerKind::Antigravity,
        HostAgentKind::Custom => TeamWorkerKind::Custom,
        HostAgentKind::Cli => TeamWorkerKind::Cli,
    }
}

/// The running task an urgent one takes the place of: of a lower priority, working (so it
/// can pause at the end of a step), on one of the urgent task's workers or of its main
/// account, and one whose pause would let the urgent task start. The lowest priority first,
/// then the one that started last (least work to set aside), then the id. None while another
/// task already yields to this one.
pub(super) fn victim(board: &mut Board, urgent: &str, candidates: &[Candidate]) -> Option<String> {
    if board
        .entries()
        .any(|entry| entry.yielding_to.as_deref() == Some(urgent))
    {
        return None;
    }
    let leader = board.get(urgent)?.job.leader;
    let mut running: Vec<(TeamPriority, Option<jiff::Timestamp>, String)> = board
        .entries()
        .filter(|entry| {
            entry.job.state == TeamJobState::Working
                && entry.wish.is_some()
                && entry.yielding_to.is_none()
                && entry.job.priority > TeamPriority::Urgent
                && (entry.job.leader == leader
                    || candidates
                        .iter()
                        .any(|candidate| works_on(entry, &candidate.key)))
        })
        .map(|entry| {
            (
                entry.job.priority,
                entry.job.run_started_at,
                entry.job.id.clone(),
            )
        })
        .collect();
    running.sort_by(|first, second| {
        second
            .0
            .cmp(&first.0)
            .then_with(|| second.1.cmp(&first.1))
            .then_with(|| first.2.cmp(&second.2))
    });
    running.into_iter().map(|(_, _, id)| id).find(|id| {
        let Some(entry) = board.get_mut(id) else {
            return false;
        };
        entry.job.state = TeamJobState::Paused;
        let frees = candidates.iter().any(|candidate| {
            let worker = match &candidate.key {
                WorkerKey::Account(account) => Worker::Account(*account),
                WorkerKey::Agent(agent) => Worker::Agent(agent),
            };
            board.may_run(leader, worker, &candidate.room).is_ok()
        });
        if let Some(entry) = board.get_mut(id) {
            entry.job.state = TeamJobState::Working;
        }
        frees
    })
}

fn works_on(entry: &Entry, key: &WorkerKey) -> bool {
    match key {
        WorkerKey::Account(account) => entry.job.helper == Some(*account),
        WorkerKey::Agent(agent) => entry.job.agent.as_deref() == Some(agent.as_str()),
    }
}
