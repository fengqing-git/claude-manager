//! The scheduler (`docs/delegation.md`〈工單〉): starts waiting tasks when an eligible worker
//! has room under the existing limits, and pauses a lower-priority task for an urgent one.
//! It runs when something changes ([`Team::kick`]) and every half minute otherwise, one pass
//! at a time; the queue itself is the stored tasks, so a restart loses nothing.

pub(super) mod choose;
mod escalated;
pub(super) mod health;
mod pick;
pub(super) mod plan;
mod rest;
pub(super) mod roles;
mod said;
mod tally;
mod urgent;

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{TeamAttemptCause, TeamJobState, TeamSpeaker};
use tokio::time::Instant;

use self::plan::{Account, AgentSlot, Leader, Planned, WorkerKey, World};
pub(super) use self::rest::{QUICK_FAILURE, Rests};
use super::Team;
use super::board::{self, Wish};
use super::jobs::CONTINUE;
use super::limits;
use super::naming;
use super::note::Note;
use super::orders;
use super::runner::Start;

/// How often a pass runs when nothing asked for one: rate limits and rests run out by
/// themselves, and account settings change outside the team.
const SLOW_TICK: Duration = Duration::from_secs(30);

impl Team {
    /// Something changed that may let a waiting task start.
    pub(crate) fn kick(&self) {
        self.wake.notify_one();
    }

    /// Runs passes until the daemon stops, and routes waiting tasks again as their teams and
    /// the workers' profiles change (`dispatch::reroute`).
    pub(crate) fn start_scheduler(self: &Arc<Self>) {
        self.follow_dispatch();
        let team = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if team.is_closing() {
                    return;
                }
                team.schedule().await;
                // A rest that ends sooner brings the next pass forward: the try it held back
                // starts on time.
                let now = jiff::Timestamp::now();
                let rest_ends = team
                    .rests
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .next_end(now);
                // So does a usage window that resets: its waiting tasks start on time.
                let reset = team
                    .quota
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .next_change(now);
                let rest_ends = [rest_ends, reset]
                    .into_iter()
                    .flatten()
                    .min()
                    .map(|until| until.duration_since(now).unsigned_abs());
                // So do the waits dispatch keeps: a task routed again, or given to a member
                // that cannot do its kind, on time.
                let waits_end = team
                    .board()
                    .next_wait_end(Instant::now())
                    .map(|end| end.saturating_duration_since(Instant::now()));
                let tick = [rest_ends, waits_end]
                    .into_iter()
                    .flatten()
                    .min()
                    .map_or(SLOW_TICK, |ends| ends.min(SLOW_TICK));
                tokio::select! {
                    () = team.wake.notified() => {}
                    () = tokio::time::sleep(tick) => {}
                }
            }
        });
    }

    /// What one minute of a worker's rest after failed starts lasts.
    pub(crate) fn set_rest_unit(&self, unit: Duration) {
        self.rests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_unit(unit);
    }

    /// Holds agents on this Mac back from new runs, or lets them go on (`open_files`): what
    /// they already run goes on, and their waiting tasks start once they are let go.
    pub(crate) fn hold_agents(&self, is_held: bool) {
        if self.agents_held.swap(is_held, Ordering::AcqRel) != is_held {
            tracing::info!(is_held, "agents on this Mac are held back");
            self.kick();
        }
    }

    pub(super) fn are_agents_held(&self) -> bool {
        self.agents_held.load(Ordering::Acquire)
    }

    /// The factory of `leader` was switched.
    pub(crate) fn factory_switched(&self, leader: InstanceId, running: bool) {
        tracing::debug!(%leader, running, "a factory was switched");
        self.kick();
    }

    /// One pass: starts what may start, says why the rest waits.
    pub(super) async fn schedule(self: &Arc<Self>) {
        let _pass = self.scheduling.lock().await;
        if self.is_closing() {
            return;
        }
        let (leaders, teams) = {
            let board = self.board();
            let leaders: BTreeSet<InstanceId> = board
                .entries()
                .filter(|entry| orders::is_waiting(entry.job.state) && entry.role().is_none())
                .map(|entry| entry.job.leader)
                .collect();
            // Teams with tasks waiting, or running on a member that may be leaving.
            let teams: BTreeSet<String> = board
                .entries()
                .filter(|entry| {
                    orders::is_waiting(entry.job.state) || board::is_active(entry.job.state)
                })
                .filter_map(|entry| entry.role().map(|(team, _)| team.to_owned()))
                .collect();
            (leaders, teams)
        };
        if leaders.is_empty() && teams.is_empty() {
            if self.have_holds_changed() {
                self.publish_rests().await;
            }
            self.tell_running();
            return;
        }
        let has_teams = !teams.is_empty();
        let world = self.world(leaders, teams).await;
        self.hand_over_running(&world).await;
        let holds = world.holds(&self.board());
        if self.tell_holds(holds) {
            self.publish_rests().await;
        }
        let plan = {
            let mut board = self.board();
            plan::plan(&mut board, &world)
        };
        for id in &plan.changed {
            if let Some(job) = self.job(id) {
                let dropped = job
                    .waiting
                    .as_ref()
                    .filter(|waiting| waiting.reason == cm_proto::TeamWaitReason::DependencyDropped)
                    .map(|waiting| waiting.jobs.clone());
                // A team's feed says when nobody in the role can take a task now.
                let queued = job
                    .waiting
                    .as_ref()
                    .filter(|waiting| {
                        super::roles::place::role_of(&job).is_some()
                            && matches!(
                                waiting.reason,
                                cm_proto::TeamWaitReason::WorkerResting
                                    | cm_proto::TeamWaitReason::WorkerUnavailable
                                    | cm_proto::TeamWaitReason::NoEligibleWorker
                                    | cm_proto::TeamWaitReason::RoleEmpty
                            )
                    })
                    .map(|waiting| waiting.until);
                self.publish(job);
                if let Some(dropped) = dropped {
                    self.tell_dependency_dropped(id, &dropped).await;
                }
                if let Some(until) = queued {
                    self.add_job_activity(id, cm_proto::TeamActivityWhat::Queued { until })
                        .await;
                }
            }
        }
        for (running, urgent) in &plan.yields {
            self.yield_to(running, urgent);
        }
        for id in &plan.placed {
            self.keep_dispatch(id).await;
        }
        for (id, worker) in plan.unpinned {
            self.add_job_activity(&id, cm_proto::TeamActivityWhat::Unpinned { worker })
                .await;
        }
        for planned in plan.starts {
            self.begin(planned).await;
        }
        if !plan.reroute.is_empty() {
            self.reroute_unplaced(plan.reroute).await;
        }
        self.reroute_due().await;
        self.tell_running();
        if has_teams {
            self.tell_workers().await;
        }
    }

    /// A task waits on dependencies that will not be accepted: its conversation hears once,
    /// at once, rather than the task waiting in silence. The person reads this too, so the
    /// tasks are named by their titles, as notes name them, never by their numbers.
    async fn tell_dependency_dropped(&self, id: &str, dropped: &[String]) {
        let named: Vec<String> = {
            let board = self.board();
            dropped
                .iter()
                .map(|dependency| match board.get(dependency) {
                    Some(other) => format!(
                        "\"{}\" ({})",
                        other.job.title,
                        board::state_name(other.job.state)
                    ),
                    None => "a task that was deleted without being accepted".to_owned(),
                })
                .collect()
        };
        let text = format!(
            "It cannot start: it depends on {}, which will not be accepted as it stands. \
             Accept or retry that task, remove it from this task's depends_on (update_task), \
             or cancel this task.",
            named.join(", ")
        );
        tracing::info!(
            job = id,
            "a task waits on a dependency that will not be accepted"
        );
        self.notify(id, cm_proto::TeamNotificationKind::Paused, &text)
            .await;
        self.needs_you(id);
    }

    /// What a pass needs besides the board, for the main accounts with waiting tasks and the
    /// teams with waiting or running ones.
    pub(in crate::team) async fn world(
        &self,
        leaders: BTreeSet<InstanceId>,
        teams: BTreeSet<String>,
    ) -> World {
        let read = self
            .store
            .call(|store| Ok((store.list_instances()?, store.list_folders()?)))
            .await;
        let Ok((instances, folders)) = read else {
            tracing::warn!("the scheduler could not read the accounts and folders");
            return World::default();
        };
        let now = Instant::now();
        let mut accounts: HashMap<InstanceId, Account> = {
            let board = self.board();
            instances
                .iter()
                .map(|instance| {
                    let name = instance.name.as_str().to_owned();
                    (
                        instance.id,
                        Account {
                            slug: naming::slug(&name, &instance.slot.command()),
                            name,
                            limit: limits::per_helper(instance.task_limit),
                            sub_sessions: self.sub_sessions.count(instance.id),
                            is_sign_in_ended: self.linux.is_sign_in_ended(instance.id),
                            connections: self.connections(&board, instance.id, now),
                            capacity: None,
                        },
                    )
                })
                .collect()
        };
        let mut views = HashMap::new();
        for leader in leaders {
            let Ok(settings) = self.settings(leader).await else {
                continue;
            };
            let caps = self.caps(leader).await;
            let agents = self
                .listed_agents(leader)
                .await
                .into_iter()
                .map(|(agent, problem)| AgentSlot {
                    is_available: problem
                        .as_ref()
                        .is_none_or(|problem| !problem.is_blocking()),
                    concurrency: usize::try_from(agent.concurrency).unwrap_or(usize::MAX),
                    id: agent.id,
                    name: agent.name,
                    kind: agent.kind,
                    model: agent.model,
                    effort: agent.effort,
                })
                .collect();
            let starts_left = self
                .starts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remaining(leader, now, caps.per_minute);
            views.insert(
                leader,
                Leader {
                    is_on: super::has_someone(&settings),
                    factory_running: settings.factory_running,
                    helpers: settings
                        .helpers
                        .iter()
                        .copied()
                        .filter(|helper| accounts.contains_key(helper))
                        .collect(),
                    agents,
                    caps,
                    sub_sessions: self.sub_sessions.count(leader),
                    starts_left,
                },
            );
        }
        let teams_read = !teams.is_empty();
        let (mut team_views, agents, held) = self.team_world(&teams, now).await;
        let goal_leads = self.goal_leads(&teams).await;
        let members: BTreeSet<InstanceId> = team_views
            .values()
            .flat_map(|team| team.roles.values())
            .flat_map(|role| &role.members)
            .filter_map(|member| match member.key {
                WorkerKey::Account(account) => Some(account),
                WorkerKey::Agent(_) => None,
            })
            .collect();
        self.read_capacities(&views, members, &mut accounts).await;
        let at = jiff::Timestamp::now();
        let quota = {
            let book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
            accounts
                .keys()
                .map(|account| (*account, book.standing(*account, at)))
                .collect()
        };
        let (profiles, headroom, outcomes) = if teams_read {
            let listed = crate::teams::profiles::read(&self.store)
                .await
                .inspect_err(|error| {
                    tracing::warn!(code = %error.code, "the scheduler could not read the profiles");
                })
                .unwrap_or_default();
            let profiles = super::dispatch::profile::Profiles::of(&listed, |agent| {
                agents.get(agent).and_then(|slot| slot.model.clone())
            });
            let outcomes = self
                .store
                .call(|store| store.team_outcomes())
                .await
                .inspect_err(|error| {
                    tracing::warn!(code = %error.code, "the scheduler could not read the records");
                })
                .unwrap_or_default();
            self.hold_to_budgets(&mut team_views, at, &jiff::tz::TimeZone::system())
                .await;
            (
                profiles,
                self.agent_headroom(at).await,
                super::dispatch::profile::Records::of(&outcomes, at),
            )
        } else {
            Default::default()
        };
        World {
            leaders: views,
            accounts,
            folders,
            resting: self
                .rests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .resting(at),
            quota,
            agents_held: self.are_agents_held(),
            now: at,
            teams: team_views,
            agents,
            held,
            goal_leads,
            profiles,
            headroom,
            outcomes,
            clock: Some(now),
        }
    }

    /// The 監工 account each goal of `teams` runs on now, or last did: the account that makes
    /// an agent's worktree when it can (`roles::git_account`).
    async fn goal_leads(&self, teams: &BTreeSet<String>) -> HashMap<String, InstanceId> {
        if teams.is_empty() {
            return HashMap::new();
        }
        let teams: Vec<String> = teams.iter().cloned().collect();
        let read = self
            .store
            .call(move |store| {
                let mut leads = HashMap::new();
                for team in &teams {
                    // A team deleted meanwhile has none.
                    let Ok(goals) = store.team_goals(team) else {
                        continue;
                    };
                    for goal in goals {
                        if let Some(lead) = goal.lead {
                            leads.insert(goal.id, lead);
                        }
                    }
                }
                Ok(leads)
            })
            .await;
        read.unwrap_or_default()
    }

    /// The teams among `wanted` as the pass sees them, the agents their roles name, and the
    /// members the person paused.
    async fn team_world(
        &self,
        wanted: &BTreeSet<String>,
        now: Instant,
    ) -> (
        HashMap<String, roles::TeamView>,
        HashMap<String, AgentSlot>,
        std::collections::HashSet<WorkerKey>,
    ) {
        if wanted.is_empty() {
            return Default::default();
        }
        let Some(read) = self.read_role_teams().await else {
            return Default::default();
        };
        let gone: BTreeSet<String> = wanted
            .iter()
            .filter(|team| !read.iter().any(|found| found.id == **team))
            .cloned()
            .collect();
        if !gone.is_empty() {
            self.forget_team_tasks(&gone);
        }
        let teams: Vec<cm_proto::Team> = read
            .into_iter()
            .filter(|team| wanted.contains(&team.id))
            .collect();
        let named: Vec<String> = roles::named_agents(&teams).into_iter().collect();
        let agents = self
            .checked_agents(&named)
            .await
            .into_iter()
            .map(|(agent, problem)| {
                (
                    agent.id.clone(),
                    AgentSlot {
                        is_available: problem
                            .as_ref()
                            .is_none_or(|problem| !problem.is_blocking()),
                        concurrency: usize::try_from(agent.concurrency).unwrap_or(usize::MAX),
                        id: agent.id,
                        name: agent.name,
                        kind: agent.kind,
                        model: agent.model,
                        effort: agent.effort,
                    },
                )
            })
            .collect();
        let held = self
            .held_workers()
            .await
            .iter()
            .map(WorkerKey::from)
            .collect();
        let views = {
            let mut starts = self
                .roles
                .starts
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            teams
                .iter()
                .map(|team| {
                    let mut view = roles::TeamView::of(team);
                    view.starts_left = starts.remaining(team.id.clone(), now, view.starts_left);
                    (team.id.clone(), view)
                })
                .collect()
        };
        (views, agents, held)
    }

    /// What the running Linux of each account a main account with waiting tasks lists has left:
    /// asked only now, while tasks wait, and at most every few seconds per account.
    async fn read_capacities(
        &self,
        leaders: &HashMap<InstanceId, Leader>,
        members: BTreeSet<InstanceId>,
        accounts: &mut HashMap<InstanceId, Account>,
    ) {
        let listed: BTreeSet<InstanceId> = leaders
            .values()
            .flat_map(|leader| leader.helpers.iter().copied())
            .chain(members)
            .filter(|helper| self.linux.running_since(*helper).is_some())
            .collect();
        let read = futures::future::join_all(
            listed
                .into_iter()
                .map(|helper| async move { (helper, self.linux.read_capacity(helper).await) }),
        )
        .await;
        for (helper, capacity) in read {
            if let Some(account) = accounts.get_mut(&helper) {
                account.capacity = capacity;
            }
        }
    }

    /// Starts a task the pass gave to a worker: a new one gets its branch and worktree and
    /// the task; one that goes on gets what waited for it in its own conversation.
    async fn begin(self: &Arc<Self>, planned: Planned) {
        let Planned {
            job: id,
            worker,
            name,
            slug,
            is_fresh,
            was,
            agent,
            handover,
        } = planned;
        let is_role = self
            .board()
            .get(&id)
            .is_some_and(|entry| entry.role().is_some());
        // A team's task carries its handoff pack to whoever takes it over: in the first
        // message when it starts over, in the instructions when the conversation goes on.
        let pack = match &handover {
            Some(_) if is_role => self
                .handoff(&id)
                .await
                .map(|pack| super::roles::render::render(&pack)),
            _ => None,
        };
        // A brief for whoever starts over on someone else's work: their last report.
        let earlier = match &handover {
            Some(_) if is_role => None,
            Some(_) if is_fresh => self
                .report(&id)
                .await
                .map(|text| super::report::returned(&text)),
            _ => None,
        };
        let start = {
            let mut board = self.board();
            let Some(entry) = board.get_mut(&id) else {
                return;
            };
            if entry.job.state != TeamJobState::Starting {
                return;
            }
            let leader = entry.job.leader;
            match entry.role() {
                Some((team, _)) => {
                    self.roles
                        .starts
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .admit(team.to_owned(), Instant::now(), usize::MAX);
                }
                None => {
                    self.starts
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .admit(leader, Instant::now(), usize::MAX);
                }
            }
            entry.job.waiting = None;
            entry.avoid = None;
            entry.avoid_cause = None;
            if let Some(handover) = &handover {
                entry.handed_from = Some((handover.from.name.clone(), handover.cause));
                entry.handed_pack = if is_fresh { None } else { pack.clone() };
                if let Some(place) = entry.job.place.as_mut() {
                    place.handovers = place.handovers.saturating_add(1);
                }
            }
            if is_fresh {
                match &worker {
                    WorkerKey::Account(account) => {
                        entry.job.helper = Some(*account);
                        entry.job.agent = None;
                    }
                    WorkerKey::Agent(agent) => {
                        entry.job.helper = None;
                        entry.job.agent = Some(agent.clone());
                    }
                }
                entry.job.helper_name = name;
                let repository = std::path::PathBuf::from(&entry.job.folder);
                // Once its worktree holds work, the task stays there whoever goes on with it.
                let has_place =
                    !entry.job.branch.is_empty() && !entry.job.cleaned && !entry.base.is_empty();
                if handover.is_some() && entry.job.cleaned && !entry.job.branch.is_empty() {
                    // Its worktree is gone: a new one starts where its branch got to.
                    entry.order.base_ref = Some(entry.job.branch.clone());
                    entry.job.branch = String::new();
                    entry.job.cleaned = false;
                }
                if entry.job.branch.is_empty()
                    || (!has_place && naming::slug_of(&entry.job.branch) != Some(&slug))
                {
                    entry.job.branch = naming::branch(&slug, &id);
                    entry.job.worktree = naming::worktree(&repository, &slug, &id)
                        .display()
                        .to_string();
                }
                let base = if has_place {
                    entry.base.clone()
                } else {
                    entry
                        .order
                        .base_ref
                        .clone()
                        .or_else(|| (!entry.base.is_empty()).then(|| entry.base.clone()))
                        .unwrap_or_else(|| "HEAD".to_owned())
                };
                if let Some(handover) = &handover {
                    entry.session = None;
                    entry.task = None;
                    let mut brief = super::handover::brief(
                        Some(&handover.from.name),
                        handover.cause,
                        &base,
                        earlier.as_deref(),
                    );
                    if let Some(pack) = &pack {
                        brief.push_str("\n\n## Handoff pack\n\n");
                        brief.push_str(&super::roles::render::fenced(pack));
                    }
                    entry.pending = Some(match entry.pending.take() {
                        Some(pending) => format!("{brief}\n\n{pending}"),
                        None => brief,
                    });
                }
                entry.base = String::new();
                entry.note = Some(Note::Starting {
                    base: base.get(..12).unwrap_or(&base).to_owned(),
                });
                // The task's first run, unless it is tried again (`team.retry`, or by itself).
                if entry.run_cause.0 != TeamAttemptCause::Retry {
                    entry.run_cause = (TeamAttemptCause::Task, None);
                }
                let task = orders::first_message(&entry.order, entry.pending.take());
                if let Some(agent) = &agent {
                    // What the main account did not choose, the user's defaults for the agent;
                    // a team's task chooses when its run starts (`roles::choice`).
                    if !is_role && entry.job.model.is_none() && entry.job.effort.is_none() {
                        entry.job.model.clone_from(&agent.model);
                        entry.job.effort.clone_from(&agent.effort);
                    }
                    entry.task = super::agents::run::kept_task(agent.kind, &task);
                } else {
                    entry.task = None;
                }
                Start::Fresh { task, base }
            } else {
                // Changes asked for; otherwise what queued it said (a reply) or going on.
                if was == TeamJobState::ChangesRequested {
                    entry.run_cause = (TeamAttemptCause::Fix, Some(entry.job.round));
                }
                entry.note = None;
                entry.running_since = Some(Instant::now());
                // Its run goes on from where it was.
                entry.job.state = TeamJobState::Working;
                let pending = entry.pending.take();
                let message = match &handover {
                    // The earlier worker's conversation goes on, with whoever takes it now.
                    Some(handover) => {
                        entry.job.helper_name.clone_from(&name);
                        let note = super::handover::resumed(
                            &handover.from.name,
                            &name,
                            handover.cause,
                            &entry.base,
                        );
                        match pending {
                            Some(pending) => format!("{note}\n\n{pending}"),
                            None => note,
                        }
                    }
                    None => pending.unwrap_or_else(|| CONTINUE.to_owned()),
                };
                Start::Again {
                    message,
                    from: TeamSpeaker::Leader,
                    images: Vec::new(),
                    carried: Vec::new(),
                }
            }
        };
        if let Some(entry) = self.board().get_mut(&id)
            && std::mem::take(&mut entry.is_retrying)
        {
            // Tried again by itself.
            entry.run_cause = (TeamAttemptCause::Retry, None);
            entry.run_by = None;
        }
        self.spawn_run(&id, start);
        if let Some(job) = self.job(&id) {
            self.publish(job);
        }
        self.save(&id).await;
        if let Some(handover) = handover {
            self.handed_over(&id, handover, &worker, is_fresh).await;
        } else if is_role {
            self.add_job_activity(&id, cm_proto::TeamActivityWhat::Started)
                .await;
        }
        tracing::info!(job = %id, fresh = is_fresh, "the scheduler started a task");
    }

    /// Keeps a handover Claude Manager decided in the task's history; `team.reassign` keeps
    /// its own when asked.
    async fn handed_over(
        &self,
        id: &str,
        handover: plan::Handover,
        to: &WorkerKey,
        is_fresh: bool,
    ) {
        tracing::info!(
            job = id,
            cause = ?handover.cause,
            conversation = !is_fresh,
            "a task's work went on with another worker"
        );
        let name = self
            .board()
            .get(id)
            .map(|entry| entry.job.helper_name.clone())
            .unwrap_or_default();
        // A team's feed says who took it over, from whom and why.
        let from = cm_proto::TeamMemberName {
            worker: match (&handover.from.helper, &handover.from.agent) {
                (Some(account), _) => cm_proto::TeamMemberRef::Account(*account),
                (None, agent) => cm_proto::TeamMemberRef::Agent(agent.clone().unwrap_or_default()),
            },
            name: handover.from.name.clone(),
        };
        self.add_job_activity(
            id,
            cm_proto::TeamActivityWhat::HandedOver {
                from,
                cause: handover.cause,
                context_kept: !is_fresh,
            },
        )
        .await;
        let Some(cause) = handover.cause else {
            return;
        };
        let to = cm_proto::TeamWorker {
            helper: match to {
                WorkerKey::Account(account) => Some(*account),
                WorkerKey::Agent(_) => None,
            },
            agent: match to {
                WorkerKey::Agent(agent) => Some(agent.clone()),
                WorkerKey::Account(_) => None,
            },
            name,
        };
        self.add_history(
            id,
            cm_proto::TeamHistoryEntry::Reassigned(cm_proto::TeamReassigned {
                by: TeamSpeaker::Leader,
                from: handover.from,
                context_lost: is_fresh,
                cause: Some(cause),
                to: Some(to),
                at: jiff::Timestamp::now(),
            }),
        )
        .await;
    }

    /// Pauses a running task so that an urgent one can start; it waits at the head of its
    /// priority and goes on by itself afterwards.
    fn yield_to(&self, running: &str, urgent: &str) {
        let job = {
            let mut board = self.board();
            let Some(entry) = board.get_mut(running) else {
                return;
            };
            let Some(wish) = entry.wish.as_ref() else {
                entry.yielding_to = None;
                return;
            };
            if entry.job.state != TeamJobState::Working {
                entry.yielding_to = None;
                return;
            }
            wish.send_replace(Wish::Pause);
            entry.job.state = TeamJobState::Pausing;
            entry.job.updated_at = jiff::Timestamp::now();
            self.view(entry)
        };
        tracing::info!(job = running, urgent, "paused a task for an urgent one");
        self.publish(job);
    }

    /// The rank that puts a waiting task of task `id`'s queue first among `priority`.
    pub(super) fn head_rank(&self, id: &str, priority: cm_proto::TeamPriority) -> i64 {
        let board = self.board();
        let queue = board
            .get(id)
            .map(|entry| super::roles::place::QueueKey::of(&entry.job));
        match queue {
            Some(queue) => super::jobs::head_of(&board, &queue, priority),
            None => super::orders::new_rank(jiff::Timestamp::now(), 0),
        }
    }
}
