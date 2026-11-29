//! Queuing tasks once dispatch routed them (`docs/team-dispatch.md`〈遞補〉, 「建立的順序」):
//! checked in the role they go to, numbered when they are queued (a task 監工 does itself takes
//! no number), kept with their description and placement, and those that wait for the person
//! put on a suggestion card.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use cm_proto::{
    Team as RoleTeam, TeamActivityWhat, TeamFallbackStep, TeamJob, TeamJobPlace, TeamNewTask,
    TeamPlacement, TeamSpeaker, TeamSuggestion, TeamSuggestionAction, TeamSuggestionState,
    TeamWork, WorkKind,
};
use jiff::Timestamp;

use super::super::super::Team;
use super::super::super::dispatch::{Routed, SuggestionAsk};
use super::super::super::naming;
use super::super::super::orders::checks::Dependency;
use super::super::super::orders::new_rank;
use super::super::super::orders::queue::{MAX_OPEN_TASKS, QueuedEntry, queued_entry};
use super::super::activity::Line;
use super::super::place::QueueKey;
use super::route::{self, Handed, Planned, Queued};
use super::{Dispatch, conflicts, dispatcher, work};

impl Team {
    /// Queues `tasks` of `team` as `routed` sends them, in `folder`; one answer per task, in
    /// order. One task that cannot be queued refuses them all.
    pub(in crate::team) async fn queue_routed(
        self: &Arc<Self>,
        dispatch: Dispatch,
        team: &RoleTeam,
        folder: &str,
        tasks: Vec<TeamNewTask>,
        works: Vec<Option<TeamWork>>,
        routed: Vec<Routed>,
    ) -> Result<Vec<Handed>, String> {
        let leader = dispatcher(team, dispatch.lead)
            .ok_or("the team has no account in any role, so nobody could take these tasks")?;
        let queue = QueueKey::Team(team.id.clone());
        let planned = {
            let board = self.board();
            route::plan(team, tasks, works, routed, &board, &queue)?
        };
        let repository = self.team_repository(team, Path::new(folder)).await?;
        self.check_allowed(&team.id, &repository, &planned).await?;
        let conflicts = {
            let board = self.board();
            conflicts_of(&board, &queue, &repository, &planned)?
        };
        let count = planned
            .iter()
            .filter(|task| matches!(task, Planned::Queue(_)))
            .count();
        if count == 0 {
            return Ok(planned
                .into_iter()
                .filter_map(|task| match task {
                    Planned::Lead { placement, after } => Some(Handed::Lead { placement, after }),
                    Planned::Queue(_) => None,
                })
                .collect());
        }
        // The user's limit on the tasks of a goal holds 監工's own dispatch only: Claude
        // Manager's tasks and the person's are never refused (`docs/team-dispatch.md`〈預算〉).
        if dispatch.by == TeamSpeaker::Leader
            && dispatch.spawned.is_none()
            && let Some(goal) = &dispatch.goal
            && let Some(refusal) = self.goal_budget_refusal(team, goal, count).await
        {
            return Err(refusal);
        }
        // A 監工's own dispatch names it in the tasks' history and the feed.
        let lead = match (dispatch.by, dispatch.lead) {
            (TeamSpeaker::Leader, Some(lead)) => Some(self.lead_named(team, lead).await),
            _ => None,
        };
        let first = crate::teams::data::take_task_numbers(
            &self.store,
            &team.id,
            u32::try_from(count).unwrap_or(u32::MAX),
        )
        .await
        .map_err(|error| {
            tracing::warn!(team = team.id, code = %error.code, "could not number new tasks");
            "Claude Manager could not number the new tasks".to_owned()
        })?;
        let now = Timestamp::now();
        let mut slots: Vec<Slot> = Vec::with_capacity(planned.len());
        {
            let mut board = self.board();
            for task in &planned {
                if let Planned::Queue(queued) = task
                    && queued.is_known_role
                {
                    self.may_hand_to_role(&board, &team.id, &queued.role)?;
                }
            }
            let open = board.count_open(&queue);
            if open.saturating_add(count) > MAX_OPEN_TASKS {
                return Err(format!(
                    "this team keeps {open} unfinished tasks, and at most {MAX_OPEN_TASKS}; \
                     accept or cancel some first"
                ));
            }
            let mut ids: Vec<Option<String>> = Vec::with_capacity(planned.len());
            let mut number = first;
            for (index, task) in planned.into_iter().enumerate() {
                let queued = match task {
                    Planned::Lead { placement, after } => {
                        ids.push(None);
                        slots.push(Slot::Lead { placement, after });
                        continue;
                    }
                    Planned::Queue(queued) => *queued,
                };
                let Queued {
                    task,
                    role,
                    is_known_role: _,
                    work,
                    placement,
                    ask,
                } = queued;
                let id = naming::job_id(|id| {
                    board.contains(id) || ids.iter().flatten().any(|new| new == id)
                })
                .ok_or("Claude Manager could not pick a task id")?;
                let depends_on = task
                    .depends_on
                    .iter()
                    .filter_map(|dependency| match dependency {
                        Dependency::Existing(id) => Some(id.clone()),
                        Dependency::Earlier(position) => ids.get(position - 1).cloned().flatten(),
                    })
                    .collect();
                let mut entry = queued_entry(QueuedEntry {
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
                number = number.saturating_add(1);
                entry.job.place = Some(TeamJobPlace {
                    team: team.id.clone(),
                    role: Some(role.clone()),
                    goal: dispatch.goal.clone(),
                    progress: None,
                    handovers: 0,
                    is_legacy: false,
                    work,
                    placement: Some(placement),
                    flow: cm_proto::TeamJobFlow::default(),
                });
                // Claude Manager's own task: what it reviews or integrates, and its member.
                if let Some(spawned) = &dispatch.spawned
                    && let Some(place) = entry.job.place.as_mut()
                {
                    place.flow = spawned.flow.clone();
                    if let Some(placement) = place.placement.as_mut() {
                        placement.is_pinned = spawned.is_pinned && placement.worker.is_some();
                    }
                }
                entry.job.conversation.clone_from(&dispatch.conversation);
                let view = self.view(&entry);
                board.insert(entry);
                ids.push(Some(id.clone()));
                slots.push(Slot::Queued {
                    id,
                    role,
                    ask,
                    view: Box::new(view),
                });
            }
            // `#2` in noConflictWith is the second task's id now that it has one.
            for (slot, named) in slots.iter().zip(&conflicts) {
                let Slot::Queued { id, .. } = slot else {
                    continue;
                };
                if named.is_empty() {
                    continue;
                }
                let kept = conflicts::ids(named, &ids, id);
                if let Some(work) = board
                    .get_mut(id)
                    .and_then(|entry| entry.job.place.as_mut())
                    .and_then(|place| place.work.as_mut())
                {
                    work.no_conflict_with = kept;
                }
            }
        }
        let asked = self
            .ask_owner(&team.id, dispatch.goal.as_ref(), &slots)
            .await;
        let created: Vec<TeamJob> = {
            let board = self.board();
            slots
                .iter()
                .filter_map(|slot| match slot {
                    Slot::Queued { id, .. } => board.get(id).map(|entry| self.view(entry)),
                    Slot::Lead { .. } => None,
                })
                .collect()
        };
        for job in &created {
            self.publish(job.clone());
            self.save(&job.id).await;
            self.keep_dispatch(&job.id).await;
            if dispatch.spawned.is_some() {
                self.keep_links(&job.id).await;
            }
            self.record_created_by(job, dispatch.by, lead.clone()).await;
            if !job.risk.is_normal() {
                self.keep_risk(&job.id, job.risk).await;
            }
        }
        self.add_activity(
            &team.id,
            Line {
                role: None,
                job: None,
                goal: dispatch.goal.clone(),
                worker: lead,
                what: TeamActivityWhat::Dispatched {
                    count: u32::try_from(created.len()).unwrap_or(u32::MAX),
                },
            },
        )
        .await;
        for (job, suggestion, action) in asked {
            self.add_job_activity(&job, TeamActivityWhat::Suggested { suggestion, action })
                .await;
        }
        tracing::info!(
            team = team.id,
            count = created.len(),
            "queued tasks for roles"
        );
        self.schedule().await;
        Ok(self.answers(slots).await)
    }

    /// Part A3's refusal of `adding` more of 監工's tasks in `goal` (`goalMaxTasks`); in tests,
    /// what the test says.
    async fn goal_budget_refusal(
        &self,
        team: &RoleTeam,
        goal: &str,
        adding: usize,
    ) -> Option<String> {
        #[cfg(test)]
        if let Some(said) = self.integration.matrices.budget_said(adding) {
            return said;
        }
        self.goal_task_refusal(team, goal, adding).await
    }

    /// One answer per task of the call, in its order: each queued task as it stands now (as it
    /// was queued, if it is gone already) with the card it waits on.
    async fn answers(&self, slots: Vec<Slot>) -> Vec<Handed> {
        let mut cards: HashMap<String, Option<TeamSuggestion>> = HashMap::new();
        let mut handed = Vec::with_capacity(slots.len());
        for slot in slots {
            let (id, view) = match slot {
                Slot::Lead { placement, after } => {
                    handed.push(Handed::Lead { placement, after });
                    continue;
                }
                Slot::Queued { id, view, .. } => (id, view),
            };
            let job = self.job(&id).map_or(view, Box::new);
            let waits_on = job
                .place
                .as_ref()
                .and_then(|place| place.placement.as_ref())
                .filter(|placement| placement.step == TeamFallbackStep::NeedsOwner)
                .and_then(|placement| placement.suggestion.clone());
            let card = match waits_on {
                Some(card) => match cards.get(&card) {
                    Some(found) => found.clone(),
                    None => {
                        let found = crate::teams::dispatch::card(&self.store, &card).await;
                        cards.insert(card, found.clone());
                        found
                    }
                },
                None => None,
            };
            handed.push(Handed::Queued {
                job,
                card: card.map(Box::new),
            });
        }
        handed
    }

    /// The checks the tasks name must be ones the user allows in this project.
    async fn check_allowed(
        &self,
        team: &str,
        repository: &Path,
        planned: &[Planned],
    ) -> Result<(), String> {
        let named = planned.iter().any(|task| {
            matches!(task, Planned::Queue(queued)
                if queued.work.as_ref().is_some_and(|work| !work.checks.is_empty()))
        });
        if !named {
            return Ok(());
        }
        let allowed = self.allowed_checks(team, repository).await;
        let allowed: Vec<&str> = allowed.iter().map(String::as_str).collect();
        for (index, task) in planned.iter().enumerate() {
            if let Planned::Queue(queued) = task
                && let Some(work) = &queued.work
            {
                work::allowed(work, &allowed)
                    .map_err(|problem| format!("task #{}: {problem}", index + 1))?;
            }
        }
        Ok(())
    }

    /// Makes or joins the suggestion card each task waiting for the person needs, one card per
    /// action (with no kind when its tasks differ), and names it on the tasks that still wait
    /// for it where they were put; a task routed elsewhere meanwhile is settled off the card. A
    /// card that cannot be made leaves its tasks waiting without one, until the next reroute.
    /// Each task now waiting on a card that asks the person, for the feed; none for a card the
    /// person declined, which asks nobody.
    async fn ask_owner(
        &self,
        team: &str,
        goal: Option<&String>,
        slots: &[Slot],
    ) -> Vec<(String, String, TeamSuggestionAction)> {
        let mut cards: Vec<Card> = Vec::new();
        for slot in slots {
            let Slot::Queued {
                id,
                role,
                ask: Some(ask),
                ..
            } = slot
            else {
                continue;
            };
            let waiting = (id.clone(), role.clone());
            match cards.iter_mut().find(|(action, ..)| *action == ask.action) {
                Some((_, kind, jobs)) => {
                    if *kind != ask.kind {
                        *kind = None;
                    }
                    jobs.push(waiting);
                }
                None => cards.push((ask.action.clone(), ask.kind, vec![waiting])),
            }
        }
        let mut made: Vec<(String, String, TeamSuggestion)> = Vec::new();
        for (action, kind, jobs) in cards {
            let ids = jobs.iter().map(|(id, _)| id.clone()).collect();
            match crate::teams::dispatch::suggest(
                &self.store,
                &self.events,
                team,
                goal.cloned(),
                kind,
                ids,
                action,
            )
            .await
            {
                Ok(card) => {
                    made.extend(jobs.into_iter().map(|(id, role)| (id, role, card.clone())))
                }
                Err(error) => {
                    tracing::warn!(team, code = %error.code, "could not make a suggestion card");
                }
            }
        }
        let (mut moved, mut asked) = (Vec::new(), Vec::new());
        {
            let mut board = self.board();
            for (id, role, card) in made {
                let placement = board
                    .get_mut(&id)
                    .and_then(|entry| entry.job.place.as_mut())
                    .and_then(|place| place.placement.as_mut())
                    .filter(|placement| {
                        placement.step == TeamFallbackStep::NeedsOwner
                            && placement.role.as_deref() == Some(role.as_str())
                            && placement
                                .suggestion
                                .as_ref()
                                .is_none_or(|named| *named == card.id)
                    });
                match placement {
                    Some(placement) => {
                        placement.suggestion = Some(card.id.clone());
                        if card.state != TeamSuggestionState::Dismissed {
                            asked.push((id, card.id, card.action));
                        }
                    }
                    None => moved.push(id),
                }
            }
        }
        if !moved.is_empty()
            && let Err(error) =
                crate::teams::dispatch::settle(&self.store, &self.events, team, &moved).await
        {
            tracing::warn!(team, code = %error.code, "could not settle the suggestions");
        }
        asked
    }
}

/// What each task's `noConflictWith` names, by its place in the call; tasks 監工 does itself
/// name none.
fn conflicts_of(
    board: &super::super::super::board::Board,
    queue: &QueueKey,
    repository: &Path,
    planned: &[Planned],
) -> Result<Vec<Vec<conflicts::Named>>, String> {
    let queued: Vec<bool> = planned
        .iter()
        .map(|task| matches!(task, Planned::Queue(_)))
        .collect();
    let repository = repository.display().to_string();
    planned
        .iter()
        .enumerate()
        .map(|(index, task)| match task {
            Planned::Queue(queued_task) => match &queued_task.work {
                Some(work) if !work.no_conflict_with.is_empty() => conflicts::resolve(
                    board,
                    queue,
                    &repository,
                    Some(index),
                    &queued,
                    &work.no_conflict_with,
                )
                .map_err(|problem| format!("task #{}: {problem}", index + 1)),
                _ => Ok(Vec::new()),
            },
            Planned::Lead { .. } => Ok(Vec::new()),
        })
        .collect()
}

/// One card to make: its action, its kind (none when its tasks differ), and each task with the
/// role it waits in.
type Card = (
    TeamSuggestionAction,
    Option<WorkKind>,
    Vec<(String, String)>,
);

/// One task of the call as it was queued, or what 監工 does itself.
enum Slot {
    Queued {
        id: String,
        /// The role it was put in to wait.
        role: String,
        ask: Option<SuggestionAsk>,
        /// The task as it was queued.
        view: Box<TeamJob>,
    },
    Lead {
        placement: TeamPlacement,
        after: Vec<String>,
    },
}
