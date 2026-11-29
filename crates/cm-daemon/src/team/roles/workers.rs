//! Every account and agent that is a member somewhere, as the scheduler sees it
//! (`teams.workers` and its event): the 成員 page, the board's column heads and the account
//! rows' badge; and pausing a member everywhere (`teams.holdWorker`, 暫停這位成員).

use std::collections::HashMap;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_proto::{
    Event, TeamAssignment, TeamMemberRef, TeamQuotaWindow, TeamRestReason, TeamWorkerKind,
    TeamWorkerState, TeamWorkerView,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::board::is_active;
use super::super::dispatch::quota;
use super::super::finish::worker_key;
use super::super::scheduler::plan::WorkerKey;
use super::super::scheduler::roles::Tally;

/// `teams.workers` is read, and told, at most this often.
const TELL_EVERY: Duration = Duration::from_secs(1);

/// What was last told, when the views were last read, and whether a later reading is due.
#[derive(Default)]
pub(in crate::team) struct Told {
    last: Option<Vec<TeamWorkerView>>,
    read_at: Option<tokio::time::Instant>,
    is_due: bool,
    /// How often the views were read. Tests only.
    #[cfg(test)]
    pub(in crate::team) reads: usize,
}

impl Team {
    /// Every member somewhere, in the order the teams list them.
    pub(in crate::team) async fn worker_views(&self) -> Vec<TeamWorkerView> {
        let teams = self.role_teams().await;
        let held = self.held_workers().await;
        let mut order: Vec<(TeamMemberRef, String)> = Vec::new();
        let mut assignments: HashMap<TeamMemberRef, Vec<TeamAssignment>> = HashMap::new();
        // One look at the board for every member: what each runs, and in which assignment.
        let mut running_of: HashMap<WorkerKey, Vec<String>> = HashMap::new();
        {
            let board = self.board();
            let tally = Tally::of(&board);
            for entry in board.entries() {
                if let Some(worker) = worker_key(entry).filter(|_| is_active(entry.job.state)) {
                    running_of
                        .entry(worker)
                        .or_default()
                        .push(entry.job.id.clone());
                }
            }
            for team in &teams {
                for role in &team.roles {
                    for member in &role.members {
                        let key = WorkerKey::from(&member.worker);
                        if !assignments.contains_key(&member.worker) {
                            order.push((member.worker.clone(), member.name.clone()));
                        }
                        let mut running = tally.assignment(&team.id, &role.id, &key);
                        // A 監工's main conversations count as its running work.
                        if let TeamMemberRef::Account(account) = member.worker
                            && role.id == cm_proto::LEAD_ROLE
                        {
                            running += self
                                .led_goals(account)
                                .iter()
                                .filter(|(led, _)| *led == team.id)
                                .count();
                        }
                        assignments.entry(member.worker.clone()).or_default().push(
                            TeamAssignment {
                                team: team.id.clone(),
                                role: role.id.clone(),
                                concurrency: member.concurrency,
                                running: u32::try_from(running).unwrap_or(u32::MAX),
                            },
                        );
                    }
                }
            }
        }
        let agent_ids: Vec<String> = order
            .iter()
            .filter_map(|(worker, _)| match worker {
                TeamMemberRef::Agent(agent) => Some(agent.clone()),
                TeamMemberRef::Account(_) => None,
            })
            .collect();
        let agents: HashMap<String, _> = self
            .checked_agents(&agent_ids)
            .await
            .into_iter()
            .map(|(agent, problem)| (agent.id.clone(), (agent, problem)))
            .collect();
        let limits: HashMap<cm_model::InstanceId, Option<u32>> = self
            .store
            .call(|store| store.list_instances())
            .await
            .map(|instances| {
                instances
                    .into_iter()
                    .map(|instance| (instance.id, instance.task_limit))
                    .collect()
            })
            .unwrap_or_default();
        let now = Timestamp::now();
        let rests = self
            .rests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .resting(now);
        let headroom = if agent_ids.is_empty() {
            HashMap::new()
        } else {
            self.agent_headroom(now).await
        };
        let mut views = Vec::with_capacity(order.len());
        for (worker, name) in order {
            let key = WorkerKey::from(&worker);
            let mut running = running_of.remove(&key).unwrap_or_default();
            running.sort();
            let is_held = held.contains(&worker);
            let mut view = TeamWorkerView {
                worker: worker.clone(),
                name,
                kind: TeamWorkerKind::Account,
                state: TeamWorkerState::Available,
                until: None,
                problem: None,
                windows: Vec::new(),
                limit: None,
                running: running.clone(),
                goals: Vec::new(),
                leading: Vec::new(),
                assignments: assignments.remove(&worker).unwrap_or_default(),
                quota: None,
            };
            let rest = rests.get(&key);
            match &worker {
                TeamMemberRef::Account(account) => {
                    if !limits.contains_key(account) {
                        // Being deleted: its rows go with it.
                        continue;
                    }
                    view.limit = limits.get(account).copied().flatten();
                    for (team, goal) in self.led_goals(*account) {
                        view.goals.push(goal.clone());
                        view.leading.push(cm_proto::TeamGoalRef { team, goal });
                    }
                    let standing = self
                        .quota
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .standing(*account, now);
                    view.windows.clone_from(&standing.windows);
                    view.quota = Some(quota::of_account(Some(&standing), now).estimate);
                    let hold = self.account_hold(*account);
                    (view.state, view.until, view.problem) = if is_held {
                        (TeamWorkerState::Held, None, None)
                    } else if hold == Some(TeamRestReason::SignInEnded) {
                        (
                            TeamWorkerState::SignedOut,
                            None,
                            Some(
                                "its Claude Code sign-in ended; sign in again in its terminal"
                                    .into(),
                            ),
                        )
                    } else if let Some((window, until)) = standing.limited {
                        let state = match window {
                            TeamQuotaWindow::FiveHour => TeamWorkerState::FiveHourLimit,
                            TeamQuotaWindow::Weekly => TeamWorkerState::WeeklyLimit,
                        };
                        (state, Some(until), None)
                    } else if let Some(reason) = hold {
                        (
                            TeamWorkerState::Unavailable,
                            None,
                            Some(hold_problem(reason)),
                        )
                    } else if let Some(rest) = rest {
                        (TeamWorkerState::Resting, Some(rest.until), None)
                    } else if !running.is_empty() || !view.goals.is_empty() {
                        (TeamWorkerState::Working, None, None)
                    } else if let Some((_, until)) = standing.nearly_full {
                        (TeamWorkerState::NearlyFull, until, None)
                    } else {
                        (TeamWorkerState::Available, None, None)
                    };
                    if view.state == TeamWorkerState::NearlyFull
                        && (!running.is_empty() || !view.goals.is_empty())
                    {
                        view.state = TeamWorkerState::Working;
                    }
                }
                TeamMemberRef::Agent(agent) => {
                    let Some((found, problem)) = agents.get(agent) else {
                        continue;
                    };
                    view.kind = super::super::scheduler::roles::kind_of(found.kind);
                    view.limit = Some(found.concurrency);
                    view.quota = Some(
                        headroom
                            .get(agent)
                            .cloned()
                            .unwrap_or_else(quota::Headroom::unknown)
                            .estimate,
                    );
                    let blocking = problem.as_ref().filter(|problem| problem.is_blocking());
                    (view.state, view.until, view.problem) = if is_held {
                        (TeamWorkerState::Held, None, None)
                    } else if let Some(problem) = blocking {
                        (
                            TeamWorkerState::Unavailable,
                            None,
                            Some(problem.text(cm_model::Language::En)),
                        )
                    } else if self.are_agents_held() {
                        (
                            TeamWorkerState::Unavailable,
                            None,
                            Some("this Mac is close to its limit of open files".into()),
                        )
                    } else if let Some(rest) = rest {
                        (TeamWorkerState::Resting, Some(rest.until), None)
                    } else if !running.is_empty() {
                        (TeamWorkerState::Working, None, None)
                    } else {
                        (TeamWorkerState::Available, None, None)
                    };
                }
            }
            views.push(view);
        }
        views
    }

    /// Tells the app the members' view when it changed. The views are read at most once a
    /// second: a pass soon after the last reading leaves it to one later reading, so frequent
    /// passes do not read them again each time.
    pub(in crate::team) async fn tell_workers(self: &Arc<Self>) {
        let now = tokio::time::Instant::now();
        let wait = {
            let mut told = self
                .roles
                .workers_told
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match told.read_at {
                Some(at) if now.duration_since(at) < TELL_EVERY => {
                    if told.is_due {
                        return;
                    }
                    told.is_due = true;
                    Some(TELL_EVERY.saturating_sub(now.duration_since(at)))
                }
                _ => {
                    told.read_at = Some(now);
                    None
                }
            }
        };
        match wait {
            None => self.tell_workers_now().await,
            Some(wait) => {
                let team = Arc::clone(self);
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    {
                        let mut told = team
                            .roles
                            .workers_told
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        told.is_due = false;
                        told.read_at = Some(tokio::time::Instant::now());
                    }
                    team.tell_workers_now().await;
                });
            }
        }
    }

    /// Reads the members' view and tells it when it changed.
    async fn tell_workers_now(&self) {
        #[cfg(test)]
        {
            self.roles
                .workers_told
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .reads += 1;
        }
        let views = self.worker_views().await;
        let is_new = {
            let mut told = self
                .roles
                .workers_told
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let is_new = told.last.as_ref().is_none_or(|last| *last != views);
            if is_new {
                told.last = Some(views.clone());
            }
            is_new
        };
        if is_new {
            self.events.publish(Event::TeamsWorkers(views));
        }
    }

    /// Pauses `worker` in every team, or lets it work again (`teams.holdWorker`): a held
    /// member takes no new task, and its tasks go to the next member of their roles (running
    /// ones as their step ends). Answers with its view; `None` for one that is no member.
    pub(in crate::team) async fn hold_worker(
        self: &Arc<Self>,
        worker: &TeamMemberRef,
        is_held: bool,
    ) -> Result<Option<TeamWorkerView>, String> {
        let is_member = self.role_teams().await.iter().any(|team| {
            team.roles
                .iter()
                .any(|role| role.members.iter().any(|member| member.worker == *worker))
        });
        if !is_member {
            return Ok(None);
        }
        if self.keep_hold(worker, is_held).await? {
            tracing::info!(
                worker = worker.key(),
                is_held,
                "a member was paused or let go on"
            );
        }
        self.schedule().await;
        self.tell_workers().await;
        Ok(self
            .worker_views()
            .await
            .into_iter()
            .find(|view| view.worker == *worker))
    }
}

/// Why an account cannot run now, in plain English.
fn hold_problem(reason: TeamRestReason) -> String {
    match reason {
        TeamRestReason::MemoryLow => "its Linux has too little memory left for one more session",
        TeamRestReason::ConnectionsFull => {
            "its conversations hold as many MCP connections as one more session can have"
        }
        TeamRestReason::SignInEnded => "its Claude Code sign-in ended",
        TeamRestReason::Held => "the user paused it",
        TeamRestReason::Quota | TeamRestReason::StartFailures => "it rests for now",
    }
    .to_owned()
}
