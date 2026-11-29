//! Adding tasks to a main account's queue and changing them while they wait. Tasks are not
//! refused for lack of room: they wait, and the scheduler starts them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    MAX_NEW_TASKS, MoveTeamTask, TeamJob, TeamJobState, TeamNewTask, TeamSpeaker, UpdateTeamTask,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::board::{Board, Entry, is_finished};
use super::super::folders::{place, resolve_cwd};
use super::super::jobs::{Refusal, refused};
use super::super::roles::place::QueueKey;
use super::super::{limits, naming};
use super::checks::{Checked, Dependency, check, check_eligibility, criteria, dependencies};
use super::{Order, RANK_SPACING, is_waiting, new_rank};

/// Unfinished tasks one main account keeps at most, waiting ones included: far more than a
/// project needs, few enough that a runaway loop stops.
pub(in crate::team) const MAX_OPEN_TASKS: usize = 2_000;

impl Team {
    /// Adds tasks for `leader` working in `folder` (a path on this computer inside a folder
    /// shared with it). `by` says who asked; the main account's Claude also passes its own
    /// working folder as `folder`.
    pub(in crate::team) async fn create_tasks(
        self: &Arc<Self>,
        leader: InstanceId,
        folder: &str,
        tasks: Vec<TeamNewTask>,
        by: TeamSpeaker,
    ) -> Result<Vec<TeamJob>, String> {
        if self.is_closing() {
            return Err("Claude Manager is stopping".into());
        }
        if tasks.is_empty() || tasks.len() > MAX_NEW_TASKS {
            return Err(format!("give 1 to {MAX_NEW_TASKS} tasks"));
        }
        self.admits_leader(leader).await?;
        let settings = self.settings(leader).await?;
        let checked: Vec<Checked> = {
            let board = self.board();
            tasks
                .into_iter()
                .enumerate()
                .map(|(index, task)| {
                    check(
                        task,
                        index,
                        &board,
                        &QueueKey::Leader(leader),
                        &settings.helpers,
                        &settings.agents,
                    )
                    .map_err(|problem| format!("task {}: {problem}", index + 1))
                })
                .collect::<Result<_, _>>()?
        };
        let repository = self.repository_of(leader, Path::new(folder)).await?;
        let count = u32::try_from(checked.len()).unwrap_or(u32::MAX);
        let first = self.take_numbers(leader, count).await?;
        let now = Timestamp::now();
        let created: Vec<TeamJob> = {
            let mut board = self.board();
            let open = board.count_open(&QueueKey::Leader(leader));
            if open.saturating_add(checked.len()) > MAX_OPEN_TASKS {
                return Err(format!(
                    "this account keeps {open} unfinished tasks, and at most {MAX_OPEN_TASKS}; \
                     accept or cancel some first"
                ));
            }
            let mut ids: Vec<String> = Vec::with_capacity(checked.len());
            let mut created = Vec::with_capacity(checked.len());
            for (index, task) in checked.into_iter().enumerate() {
                let id = naming::job_id(|id| board.contains(id) || ids.iter().any(|new| new == id))
                    .ok_or("Claude Manager could not pick a task id")?;
                let depends_on = task
                    .depends_on
                    .iter()
                    .filter_map(|dependency| match dependency {
                        Dependency::Existing(id) => Some(id.clone()),
                        Dependency::Earlier(position) => ids.get(position - 1).cloned(),
                    })
                    .collect();
                let number = first.saturating_add(u32::try_from(index).unwrap_or(u32::MAX));
                let entry = queued_entry(QueuedEntry {
                    id: id.clone(),
                    leader,
                    number,
                    rank: new_rank(now, index),
                    task,
                    depends_on,
                    repository: &repository,
                    origin_cwd: folder.to_owned(),
                    now,
                });
                created.push(self.view(&entry));
                board.insert(entry);
                ids.push(id);
            }
            created
        };
        for job in &created {
            self.publish(job.clone());
            self.save(&job.id).await;
            self.record_created(job, by).await;
            if job.risk == cm_proto::TeamRisk::High {
                self.keep_risk(&job.id, job.risk).await;
            }
        }
        tracing::info!(%leader, count = created.len(), "queued tasks");
        self.schedule().await;
        Ok(created.iter().filter_map(|job| self.job(&job.id)).collect())
    }

    /// The repository around `folder`, which must be in a folder shared with `leader`.
    pub(in crate::team) async fn repository_of(
        &self,
        leader: InstanceId,
        folder: &Path,
    ) -> Result<PathBuf, String> {
        let folders = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let folder = folder.to_owned();
        tokio::task::spawn_blocking(move || {
            let resolved = resolve_cwd(&folder, &folders, leader)?;
            Ok::<_, String>(place(&resolved, &folders, leader)?.repository)
        })
        .await
        .map_err(|_| "the folder could not be checked".to_owned())?
    }

    pub(in crate::team) async fn update_task(
        self: &Arc<Self>,
        update: UpdateTeamTask,
    ) -> Result<TeamJob, Refusal> {
        let id = update.job.clone();
        let (leader, place) = self
            .board()
            .get(&id)
            .map(|entry| {
                let place = entry
                    .role()
                    .map(|(team, role)| (team.to_owned(), role.to_owned()));
                (entry.job.leader, place)
            })
            .ok_or(Refusal::Unknown)?;
        // Whom eligibility may name: the main account's lists, or the members of the task's
        // role (the one it goes to, when that changes).
        let (place, helpers, agents) = match place {
            Some((team, current)) => {
                let found = self
                    .role_team(&team)
                    .await
                    .ok_or_else(|| refused("the task's team was deleted"))?;
                let role = match &update.role {
                    Some(named) => super::super::roles::create::role_for(&found, Some(named))
                        .map_err(Refusal::NotNow)?,
                    None => found
                        .roles
                        .iter()
                        .find(|role| role.id == current)
                        .ok_or_else(|| refused("the task's role was removed from its team"))?,
                };
                let (mut helpers, mut agents) = (Vec::new(), Vec::new());
                for member in &role.members {
                    match &member.worker {
                        cm_proto::TeamMemberRef::Account(account) => helpers.push(*account),
                        cm_proto::TeamMemberRef::Agent(agent) => agents.push(agent.clone()),
                    }
                }
                let moved_to = (role.id != current).then(|| role.id.clone());
                (Some((found, moved_to)), helpers, agents)
            }
            None => {
                if update.role.is_some() {
                    return Err(refused("only a task of a team has a role"));
                }
                let settings = self.settings(leader).await.map_err(Refusal::NotNow)?;
                (None, settings.helpers, settings.agents)
            }
        };
        let title = update
            .title
            .as_deref()
            .map(limits::title)
            .transpose()
            .map_err(Refusal::NotNow)?;
        if let Some(task) = &update.task {
            limits::message(task, "task").map_err(Refusal::NotNow)?;
        }
        let criteria = update
            .criteria
            .as_deref()
            .map(criteria)
            .transpose()
            .map_err(Refusal::NotNow)?;
        let folder = match (&update.folder, &place) {
            (Some(folder), Some((found, _))) => Some(
                self.team_repository(found, Path::new(folder))
                    .await
                    .map_err(Refusal::NotNow)?,
            ),
            (Some(folder), None) => Some(
                self.repository_of(leader, Path::new(folder))
                    .await
                    .map_err(Refusal::NotNow)?,
            ),
            (None, _) => None,
        };
        let team_id = place.as_ref().map(|(found, _)| found.id.clone());
        let work = match (update.work, &team_id) {
            (Some(_), None) => {
                return Err(refused("only a task of a team describes its work"));
            }
            (Some(work), Some(team_id)) => {
                let repository = match &folder {
                    Some(repository) => Some(repository.clone()),
                    None => self
                        .board()
                        .get(&id)
                        .map(|entry| PathBuf::from(&entry.job.folder)),
                };
                Some(
                    self.checked_work(&id, team_id, repository.as_deref(), work)
                        .await
                        .map_err(Refusal::NotNow)?,
                )
            }
            (None, _) => None,
        };
        let is_team_task = team_id.is_some();
        let new_kind = work.as_ref().and_then(|work| work.kind);
        let moved_to = place.and_then(|(_, moved_to)| moved_to);
        let is_moved = moved_to.is_some();
        let routes_again = {
            let mut board = self.board();
            let entry = board.get(&id).ok_or(Refusal::Unknown)?;
            let is_new = never_started(entry);
            let is_unplaced = has_no_worktree(entry);
            let wants_move = update.eligibility.is_some() || folder.is_some();
            // A failed task may only move, or change while it has no worktree.
            let is_failed = entry.job.state == TeamJobState::Failed;
            if is_finished(entry.job.state) && !(is_failed && (is_unplaced || wants_move)) {
                return Err(refused("the task has finished"));
            }
            if (update.task.is_some() || update.criteria.is_some()) && !is_new {
                return Err(refused(
                    "the task started already; its text and criteria stay as they were (send \
                     it back with feedback instead)",
                ));
            }
            if wants_move && !is_new && !is_unplaced {
                return Err(refused(if entry.base.is_empty() {
                    "only a task that waits, failed or paused can change its folder or \
                     eligibility"
                } else {
                    "the task already has a worktree in its folder, and moving it would lose \
                     that work; reassign it to go on from its branch, or create a new task \
                     in the other folder"
                }));
            }
            if moved_to.is_some() && !is_waiting(entry.job.state) {
                return Err(refused("only a waiting task can go to another role"));
            }
            if let (Some(role), Some((team, _))) = (&moved_to, entry.role()) {
                self.may_hand_to_role(&board, team, role)
                    .map_err(Refusal::NotNow)?;
            }
            if let Some(eligibility) = &update.eligibility {
                check_eligibility(eligibility, &helpers, &agents).map_err(Refusal::NotNow)?;
            }
            if work.is_some() && !is_waiting(entry.job.state) {
                return Err(refused("only a waiting task's work can change"));
            }
            let depends_on = match &update.depends_on {
                Some(references) => {
                    if !is_waiting(entry.job.state) {
                        return Err(refused("only a waiting task's dependencies can change"));
                    }
                    let queue = QueueKey::of(&entry.job);
                    Some(dependencies(&board, &queue, &id, references).map_err(Refusal::NotNow)?)
                }
                None => None,
            };
            let entry = board.get_mut(&id).ok_or(Refusal::Unknown)?;
            if let Some(title) = title {
                entry.job.title = title;
            }
            if let Some(task) = update.task {
                entry.order.spec = Some(task);
            }
            if let Some(criteria) = criteria {
                entry.order.criteria = criteria;
            }
            if let Some(role) = moved_to {
                to_role(entry, role.clone(), is_unplaced);
                named_to(entry, role, new_kind);
            }
            if let Some(eligibility) = update.eligibility {
                entry.job.eligibility = eligibility;
                unpin(entry);
            }
            if let Some(repository) = folder {
                let repository = repository.display().to_string();
                if repository != entry.job.folder {
                    // What it started from belongs to the old repository.
                    entry.order.base_ref = None;
                }
                entry.job.folder = repository;
                unpin(entry);
            }
            if let Some(depends_on) = depends_on {
                entry.job.depends_on = depends_on;
            }
            if let Some(priority) = update.priority
                && priority != entry.job.priority
            {
                entry.job.priority = priority;
            }
            // A new description replaces the old one whole; a new kind, engine or platform
            // routes a task that never started again (`docs/team-dispatch.md`〈任務描述〉、
            // 〈平台〉). Moved to a role by name in the same call: it stays there.
            let routes_again = match (work, entry.job.place.as_mut()) {
                (Some(work), Some(place)) => {
                    let old = place.work.as_ref();
                    let differs = old.and_then(|old| old.kind) != work.kind
                        || old.and_then(|old| old.engine) != work.engine
                        || old.and_then(|old| old.platform).unwrap_or_default()
                            != work.platform.unwrap_or_default();
                    place.work = Some(work);
                    is_new && differs && !is_moved
                }
                _ => false,
            };
            if is_moved {
                board.forget_waits(&id);
            }
            routes_again
        };
        if is_team_task {
            self.keep_dispatch(&id).await;
        }
        if let (true, Some(team)) = (is_moved, &team_id) {
            self.settle_task(team, &id).await;
        }
        if let Some(risk) = update.risk {
            if !self.keep_risk(&id, risk).await {
                return Err(refused("Claude Manager could not keep the task's risk"));
            }
            if let Some(entry) = self.board().get_mut(&id) {
                entry.job.risk = risk;
            }
        }
        let job = self
            .change(&id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        if routes_again {
            self.route_task_again(&id, super::super::dispatch::Again::Changed)
                .await;
        }
        // Why it waits is worked out again now (a dependency removed, a folder changed): the
        // answer and the clients see it, and it starts at once if it may.
        self.schedule().await;
        Ok(self.job(&id).unwrap_or(job))
    }

    /// Puts a waiting task before another waiting task of the same main account, or last in
    /// its priority.
    pub(in crate::team) async fn move_task(
        self: &Arc<Self>,
        moved: MoveTeamTask,
    ) -> Result<TeamJob, Refusal> {
        let id = moved.job.clone();
        let (priority, rank, shifted) = {
            let board = self.board();
            let entry = board.get(&id).ok_or(Refusal::Unknown)?;
            if !is_waiting(entry.job.state) {
                return Err(refused("only a waiting task can be moved"));
            }
            let queue = QueueKey::of(&entry.job);
            let before = match moved.before.as_deref() {
                Some(reference) => {
                    let before = board
                        .resolve(&queue, reference)
                        .and_then(|before| board.get(&before))
                        .ok_or(Refusal::Unknown)?;
                    if !is_waiting(before.job.state) {
                        return Err(refused("tasks can only be put before a waiting task"));
                    }
                    if before.job.id == id {
                        return Err(refused("a task cannot go before itself"));
                    }
                    Some(before)
                }
                None => None,
            };
            let priority = moved
                .priority
                .or(before.map(|before| before.job.priority))
                .unwrap_or(entry.job.priority);
            if let Some(before) = before
                && before.job.priority != priority
            {
                return Err(refused("the task it goes before has another priority"));
            }
            let mut queue: Vec<(i64, String)> = board
                .entries()
                .filter(|other| {
                    queue.holds(&other.job)
                        && other.job.priority == priority
                        && is_waiting(other.job.state)
                        && other.job.id != id
                })
                .map(|other| (other.job.rank, other.job.id.clone()))
                .collect();
            queue.sort();
            let (rank, shifted) = place_rank(&queue, before.map(|before| before.job.id.as_str()));
            (priority, rank, shifted)
        };
        for (other, rank) in shifted {
            self.change(&other, true, |entry| entry.job.rank = rank)
                .await;
        }
        let job = self
            .change(&id, true, |entry| {
                entry.job.priority = priority;
                entry.job.rank = rank;
            })
            .await
            .ok_or(Refusal::Unknown)?;
        self.kick();
        Ok(job)
    }
}

impl Board {
    /// Tasks of `queue` (a main account's own, or a team's) that have not finished, waiting
    /// ones included.
    pub(in crate::team) fn count_open(&self, queue: &QueueKey) -> usize {
        self.entries()
            .filter(|entry| queue.holds(&entry.job) && !is_finished(entry.job.state))
            .count()
    }
}

/// No worktree was made for it, and nothing runs: it can still move, and go to anyone.
pub(in crate::team) fn has_no_worktree(entry: &Entry) -> bool {
    entry.base.is_empty()
        && entry.wish.is_none()
        && matches!(
            entry.job.state,
            TeamJobState::Queued
                | TeamJobState::ChangesRequested
                | TeamJobState::Failed
                | TeamJobState::Paused
        )
}

/// Frees a task without a worktree from the worker it had, so that it starts afresh with
/// whoever may take it, where its folder now is.
pub(in crate::team) fn unpin(entry: &mut Entry) {
    entry.job.helper = None;
    entry.job.agent = None;
    entry.job.helper_name = String::new();
    entry.job.branch = String::new();
    entry.job.worktree = String::new();
    entry.session = None;
    entry.task = None;
}

/// Hands a waiting task of a team to another of its roles: whom its eligibility named were
/// the old role's, and the member it had is not the new role's to keep. A task with work
/// goes on in its worktree and branch with a member of the new role, told what came before.
pub(in crate::team) fn to_role(entry: &mut Entry, role: String, is_unplaced: bool) {
    if let Some(place) = entry.job.place.as_mut() {
        place.role = Some(role);
    }
    entry.job.eligibility = cm_proto::TeamEligibility::default();
    entry.failed_members.clear();
    if is_unplaced {
        unpin(entry);
    } else if let Some(worker) = super::super::finish::worker_key(entry) {
        entry.avoid = Some(worker);
        entry.avoid_cause = None;
        entry.job.helper = None;
        entry.job.agent = None;
    }
}

/// A task of a team moved to `role` by name: placed there as named, by `kind` when its new
/// description gives one, else the kind it had (`docs/team-dispatch.md`〈第 1 階段實作備註〉).
pub(in crate::team) fn named_to(entry: &mut Entry, role: String, kind: Option<cm_proto::WorkKind>) {
    let Some(place) = entry.job.place.as_mut() else {
        return;
    };
    let kind = kind
        .or_else(|| place.work.as_ref().and_then(|work| work.kind))
        .or_else(|| {
            place
                .placement
                .as_ref()
                .and_then(|placement| placement.kind)
        });
    place.placement = Some(cm_proto::TeamPlacement {
        step: cm_proto::TeamFallbackStep::Named,
        role: Some(role),
        from_role: None,
        kind,
        worker: None,
        factors: Vec::new(),
        is_pinned: false,
        suggestion: None,
        at: Timestamp::now(),
    });
}

/// Never given a worker or run: its text, criteria and eligibility may still change.
pub(in crate::team) fn never_started(entry: &Entry) -> bool {
    entry.job.state == TeamJobState::Queued
        && entry.job.helper.is_none()
        && entry.job.agent.is_none()
        && entry.job.run_started_at.is_none()
}

/// The rank that puts a task just before `before` in `queue` (sorted, without the task), or
/// last; and the tasks that must move down to make room, with their new ranks.
fn place_rank(queue: &[(i64, String)], before: Option<&str>) -> (i64, Vec<(String, i64)>) {
    let Some(index) = before.and_then(|before| queue.iter().position(|(_, id)| id == before))
    else {
        let last = queue.last().map_or_else(
            || new_rank(Timestamp::now(), 0),
            |(rank, _)| rank.saturating_add(RANK_SPACING),
        );
        return (last, Vec::new());
    };
    let next = queue[index].0;
    let previous = index
        .checked_sub(1)
        .map(|index| queue[index].0)
        .unwrap_or_else(|| next.saturating_sub(2 * RANK_SPACING));
    if next.saturating_sub(previous) >= 2 {
        return (previous + (next - previous) / 2, Vec::new());
    }
    // No room between them: the tasks from `before` on move down.
    let shifted = queue[index..]
        .iter()
        .enumerate()
        .map(|(offset, (_, id))| {
            let offset = i64::try_from(offset).unwrap_or(i64::MAX);
            (
                id.clone(),
                next.saturating_add(RANK_SPACING.saturating_mul(offset.saturating_add(1))),
            )
        })
        .collect();
    (next, shifted)
}

pub(in crate::team) struct QueuedEntry<'a> {
    pub(in crate::team) id: String,
    pub(in crate::team) leader: InstanceId,
    pub(in crate::team) number: u32,
    pub(in crate::team) rank: i64,
    pub(in crate::team) task: Checked,
    pub(in crate::team) depends_on: Vec<String>,
    pub(in crate::team) repository: &'a Path,
    pub(in crate::team) origin_cwd: String,
    pub(in crate::team) now: Timestamp,
}

pub(in crate::team) fn queued_entry(queued: QueuedEntry<'_>) -> Entry {
    let QueuedEntry {
        id,
        leader,
        number,
        rank,
        task,
        depends_on,
        repository,
        origin_cwd,
        now,
    } = queued;
    let mut entry = Entry::new_waiting(id, leader, now);
    entry.job.number = number;
    entry.job.priority = task.priority;
    entry.job.risk = task.risk;
    entry.job.rank = rank;
    entry.job.eligibility = task.eligibility;
    entry.job.depends_on = depends_on;
    entry.job.folder = repository.display().to_string();
    entry.job.title = task.title;
    entry.job.model.clone_from(&task.model);
    entry.job.effort.clone_from(&task.effort);
    entry.order = Order {
        origin_cwd: Some(origin_cwd),
        base_ref: Some(task.base),
        spec: Some(task.spec),
        criteria: task.criteria,
        model: task.model,
        effort: task.effort,
    };
    entry
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
