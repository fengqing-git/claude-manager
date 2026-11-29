//! What runs where, counted once per scheduling pass and kept up to date as the pass plans:
//! each assignment's tasks, each account's load and runs about to start, each agent's tasks,
//! and the runs that pause for an urgent task. Counting these again for every waiting task
//! made a pass over thousands of them hold the board for a quarter of a second.

use std::collections::HashMap;

use cm_model::InstanceId;
use cm_proto::TeamJobState;

use super::super::board::{Board, Entry, is_active, is_led_by};
use super::super::finish::worker_key;
use super::super::limits::Limit;
use super::plan::{WorkerKey, World};
use super::roles::MemberSlot;

/// What limits a member beside its assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum WorkerRoom {
    /// An account: its own limit (`Limit::Open` without one) and its sub-sessions open now.
    Account(Limit, usize),
    /// An agent: its concurrency.
    Agent(usize),
}

pub(in crate::team) fn room_of(world: &World, worker: &WorkerKey) -> WorkerRoom {
    match worker {
        WorkerKey::Account(account) => world
            .accounts
            .get(account)
            .map_or(WorkerRoom::Account(Limit::Open, 0), |found| {
                WorkerRoom::Account(found.limit, found.sub_sessions)
            }),
        WorkerKey::Agent(agent) => WorkerRoom::Agent(
            world
                .agents
                .get(agent)
                .map_or(1, |slot| slot.concurrency.max(1)),
        ),
    }
}

/// Why a member may not take a task now, in words and as `team.reassign`'s `reason`
/// (`docs/role-teams.md`〈手動換人〉).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct NotFree {
    pub(in crate::team) text: String,
    pub(in crate::team) reason: &'static str,
}

impl NotFree {
    pub(in crate::team) fn new(reason: &'static str, text: String) -> Self {
        Self { text, reason }
    }
}

/// How many tasks a member runs now, as the room check needs them.
#[derive(Debug, Clone, Copy, Default)]
struct Running {
    /// Of this assignment.
    here: usize,
    /// Everything an account runs itself (`Board::load`, sub-sessions aside).
    load: usize,
    /// Everything an agent works on.
    agent: usize,
}

/// Whether one more task of the assignment fits `member` with `running`.
fn room_check(member: &MemberSlot, room: &WorkerRoom, running: Running) -> Result<(), NotFree> {
    if running.here >= member.concurrency {
        return Err(NotFree::new(
            "assignment_full",
            format!(
                "{} already runs {} of this role's tasks, as many as it takes at once",
                member.name, running.here
            ),
        ));
    }
    match (&member.key, room) {
        (WorkerKey::Account(_), WorkerRoom::Account(Limit::Total(limit), subs)) => {
            let load = running.load.saturating_add(*subs);
            if load >= *limit {
                return Err(NotFree::new(
                    "member_full",
                    format!(
                        "{} runs at most {limit} at once, as the user set it, counting its \
                         sub-sessions and every task it works on, and {load} are running",
                        member.name
                    ),
                ));
            }
            Ok(())
        }
        (WorkerKey::Agent(_), WorkerRoom::Agent(limit)) if running.agent >= *limit => {
            Err(NotFree::new(
                "member_full",
                format!(
                    "{} already works on {} tasks, as many as it takes at once",
                    member.name, running.agent
                ),
            ))
        }
        _ => Ok(()),
    }
}

impl Board {
    /// This assignment's tasks running now.
    pub(in crate::team) fn assignment_running(
        &self,
        team: &str,
        role: &str,
        worker: &WorkerKey,
    ) -> usize {
        self.entries()
            .filter(|entry| {
                is_active(entry.job.state)
                    && entry.role() == Some((team, role))
                    && worker_key(entry).as_ref() == Some(worker)
            })
            .count()
    }

    /// Whether one more task of `role` in `team` may run on `member` now.
    pub(in crate::team) fn may_run_role(
        &self,
        team: &str,
        role: &str,
        member: &MemberSlot,
        room: &WorkerRoom,
    ) -> Result<(), NotFree> {
        let running = Running {
            here: self.assignment_running(team, role, &member.key),
            load: match &member.key {
                WorkerKey::Account(account) => self.load(*account, 0),
                WorkerKey::Agent(_) => 0,
            },
            agent: match &member.key {
                WorkerKey::Agent(agent) => self.active_for_agent(agent),
                WorkerKey::Account(_) => 0,
            },
        };
        room_check(member, room, running)
    }
}

/// Counts by team, role and member.
type Assignments = HashMap<String, HashMap<String, HashMap<WorkerKey, usize>>>;

/// A task a member worked on last, for continuity (`docs/team-dispatch.md`〈分數〉).
#[derive(Debug, Clone)]
pub(in crate::team) struct Done {
    pub(in crate::team) job: String,
    pub(in crate::team) goal: Option<String>,
    pub(in crate::team) areas: Vec<String>,
    pub(in crate::team) at: jiff::Timestamp,
}

/// See the module's description.
#[derive(Debug, Default)]
pub(in crate::team) struct Tally {
    assignments: Assignments,
    loads: HashMap<InstanceId, usize>,
    agents: HashMap<String, usize>,
    starting: HashMap<InstanceId, usize>,
    /// Running tasks asked to pause for an urgent one, by the urgent one.
    yielding: HashMap<String, Vec<String>>,
    /// Each team's tasks running now, for its `maxRunning`.
    teams: HashMap<String, usize>,
    /// The tasks of each team each member worked on last.
    done: HashMap<(String, WorkerKey), Vec<Done>>,
}

impl Tally {
    pub(in crate::team) fn of(board: &Board) -> Self {
        let mut tally = Self::default();
        for entry in board.entries() {
            tally.count(entry);
            tally.remember(entry);
            if let Some(urgent) = &entry.yielding_to {
                tally
                    .yielding
                    .entry(urgent.clone())
                    .or_default()
                    .push(entry.job.id.clone());
            }
        }
        for yielding in tally.yielding.values_mut() {
            yielding.sort();
        }
        tally
    }

    /// Keeps who last worked on a task of a team, for continuity.
    fn remember(&mut self, entry: &Entry) {
        let (Some(place), Some(worker)) = (entry.job.place.as_ref(), worker_key(entry)) else {
            return;
        };
        self.done
            .entry((place.team.clone(), worker))
            .or_default()
            .push(Done {
                job: entry.job.id.clone(),
                goal: place.goal.clone(),
                areas: place
                    .work
                    .as_ref()
                    .map(|work| work.areas.clone())
                    .unwrap_or_default(),
                at: entry.job.updated_at,
            });
    }

    /// Counts `entry` where it runs, if it does.
    fn count(&mut self, entry: &Entry) {
        if !is_active(entry.job.state) {
            return;
        }
        let job = &entry.job;
        if let Some((team, _)) = entry.role() {
            *self.teams.entry(team.to_owned()).or_default() += 1;
        }
        if let (Some((team, role)), Some(worker)) = (entry.role(), worker_key(entry)) {
            *self
                .assignments
                .entry(team.to_owned())
                .or_default()
                .entry(role.to_owned())
                .or_default()
                .entry(worker)
                .or_default() += 1;
        }
        // As `Board::load` counts: the tasks an account hands out itself, and those it does.
        let led = is_led_by(job, job.leader).then_some(job.leader);
        let done_by = job.helper.filter(|helper| Some(*helper) != led);
        for account in led.into_iter().chain(done_by) {
            *self.loads.entry(account).or_default() += 1;
        }
        if let Some(agent) = &job.agent {
            *self.agents.entry(agent.clone()).or_default() += 1;
        }
        if let Some(helper) = job.helper
            && job.state == TeamJobState::Starting
        {
            *self.starting.entry(helper).or_default() += 1;
        }
    }

    /// The pass gave `entry` to its worker just now: it is `starting` there.
    pub(in crate::team) fn started(&mut self, entry: &Entry) {
        self.count(entry);
    }

    /// The pass asked `running` to pause for `urgent`.
    pub(in crate::team) fn yields(&mut self, running: &str, urgent: &str) {
        self.yielding
            .entry(urgent.to_owned())
            .or_default()
            .push(running.to_owned());
    }

    /// The runs that pause for `urgent`.
    pub(in crate::team) fn yielding_to(&self, urgent: &str) -> &[String] {
        self.yielding.get(urgent).map_or(&[], Vec::as_slice)
    }

    pub(in crate::team) fn assignment(&self, team: &str, role: &str, worker: &WorkerKey) -> usize {
        self.assignments
            .get(team)
            .and_then(|roles| roles.get(role))
            .and_then(|members| members.get(worker))
            .copied()
            .unwrap_or(0)
    }

    /// The team's tasks running now.
    pub(in crate::team) fn team_running(&self, team: &str) -> usize {
        self.teams.get(team).copied().unwrap_or(0)
    }

    /// Everything an account runs itself, as `Board::load` counts it.
    pub(in crate::team) fn load(&self, account: InstanceId) -> usize {
        self.loads.get(&account).copied().unwrap_or(0)
    }

    /// Every task an agent works on.
    pub(in crate::team) fn agent_running(&self, agent: &str) -> usize {
        self.agents.get(agent).copied().unwrap_or(0)
    }

    /// The tasks of `team` that `worker` worked on last.
    pub(in crate::team) fn done_by(&self, team: &str, worker: &WorkerKey) -> &[Done] {
        self.done
            .get(&(team.to_owned(), worker.clone()))
            .map_or(&[], Vec::as_slice)
    }

    /// The account's runs handed to it that have not started their program yet.
    pub(in crate::team) fn starting(&self, account: InstanceId) -> usize {
        self.starting.get(&account).copied().unwrap_or(0)
    }

    /// Whether one more task of `role` in `team` may run on `member` now; with `freed`, as if
    /// that running task had paused.
    pub(in crate::team) fn may_run_role(
        &self,
        team: &str,
        role: &str,
        member: &MemberSlot,
        room: &WorkerRoom,
        freed: Option<&Entry>,
    ) -> Result<(), NotFree> {
        let mut running = Running {
            here: self.assignment(team, role, &member.key),
            load: match &member.key {
                WorkerKey::Account(account) => self.loads.get(account).copied().unwrap_or(0),
                WorkerKey::Agent(_) => 0,
            },
            agent: match &member.key {
                WorkerKey::Agent(agent) => self.agents.get(agent).copied().unwrap_or(0),
                WorkerKey::Account(_) => 0,
            },
        };
        if let Some(freed) = freed.filter(|freed| is_active(freed.job.state)) {
            let job = &freed.job;
            if freed.role() == Some((team, role)) && worker_key(freed).as_ref() == Some(&member.key)
            {
                running.here = running.here.saturating_sub(1);
            }
            match &member.key {
                WorkerKey::Account(account) => {
                    let counts = (is_led_by(job, job.leader) && job.leader == *account)
                        || job.helper == Some(*account);
                    if counts {
                        running.load = running.load.saturating_sub(1);
                    }
                }
                WorkerKey::Agent(agent) => {
                    if job.agent.as_deref() == Some(agent.as_str()) {
                        running.agent = running.agent.saturating_sub(1);
                    }
                }
            }
        }
        room_check(member, room, running)
    }
}
