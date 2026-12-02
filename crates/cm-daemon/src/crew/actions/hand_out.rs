//! Handing tasks out: each to the member named, never to another.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewProject, CrewSpeaker, CrewTask, CrewTaskState, CrewWorkspace,
    MAX_CREW_SPEC_BYTES, MAX_CREW_TITLE_CHARS, STANDARD_TIER, TeamMemberRef,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::crew::board::{Live, Task};
use crate::crew::directory::validate::{self, invalid};
use crate::crew::ids;
use crate::crew::{Crew, State};

const MAX_PER_MINUTE: usize = 60;
/// Most tasks of one project that are not closed.
const MAX_OPEN: usize = 2000;
const MAX_LINKS: usize = 50;
const MAX_REFERENCE_CHARS: usize = 64;

/// One task of `start`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::crew) struct NewTask {
    pub(in crate::crew) title: String,
    pub(in crate::crew) spec: String,
    /// A card's name or id.
    pub(in crate::crew) member: String,
    #[serde(default)]
    pub(in crate::crew) depends_on: Vec<String>,
    #[serde(default)]
    pub(in crate::crew) uses: Vec<String>,
    #[serde(default)]
    pub(in crate::crew) workspace: Option<CrewWorkspace>,
    #[serde(default)]
    pub(in crate::crew) model: Option<String>,
    #[serde(default)]
    pub(in crate::crew) effort: Option<String>,
    #[serde(default)]
    pub(in crate::crew) tier: Option<String>,
    #[serde(default, rename = "ref")]
    pub(in crate::crew) reference: Option<String>,
    /// Ahead of everything that waits.
    #[serde(default)]
    pub(in crate::crew) first: bool,
}

impl Crew {
    /// Hands one task out; refused in words that say what to do.
    pub(in crate::crew) async fn hand_out(
        self: &Arc<Self>,
        goal: &str,
        new: NewTask,
    ) -> Result<CrewTask, ApiError> {
        if !self.limits.within(&format!("start {goal}"), MAX_PER_MINUTE) {
            return Err(invalid(
                "start",
                "too_fast",
                format!("at most {MAX_PER_MINUTE} tasks a minute for one goal; wait a little"),
            ));
        }
        let spec = validate::text("spec", &new.spec, MAX_CREW_SPEC_BYTES)?;
        if spec.is_empty() {
            return Err(invalid(
                "spec",
                "empty",
                "spec is empty: say what to do and when it is done",
            ));
        }
        validate::no_secret("spec", &spec)?;
        let id = self.new_task_id().await?;
        let has_tier = new.tier.is_some();
        let task = self.new_task(goal, id.clone(), new).await?;
        if has_tier {
            self.offered_tier(&task.worker, task.model.as_deref(), task.tier.as_deref())
                .await?;
        }
        for dependency in &task.depends_on {
            self.known_dependency(&task, dependency).await?;
        }
        let record = task.record();
        let seqs = self
            .store
            .call(move |store| store.add_crew_tasks(&[(record, spec)]))
            .await?;
        {
            let mut state = self.state();
            let seq = seqs.first().copied().unwrap_or_default();
            state.tasks.insert(id.clone(), Task { seq, ..task });
        }
        // The task is there: one that cannot be read now only waits a little longer.
        if let Err(error) = self.recall_closed().await {
            tracing::warn!(task = id, code = %error.code, "could not read how the tasks it waits for were closed");
        }
        self.note(&id, CrewEventKind::Created, Some(CrewSpeaker::Lead), None)
            .await;
        self.publish_task(&id);
        self.kick();
        self.task_view(&id).await
    }

    async fn new_task(&self, goal: &str, id: String, new: NewTask) -> Result<Task, ApiError> {
        let title = validate::line("title", &new.title, MAX_CREW_TITLE_CHARS)?;
        let reference = new
            .reference
            .as_deref()
            .map(|reference| validate::line("ref", reference, MAX_REFERENCE_CHARS))
            .transpose()?;
        let model = crate::teams::validate::option_name("model", new.model)?;
        let effort = validate::short_option("effort", new.effort)?;
        let tier = validate::tier(new.tier)?;
        check_links(&new.depends_on, &new.uses)?;
        let state = self.state();
        let found = state
            .goals
            .get(goal)
            .ok_or_else(|| crate::crew::goals::goal_not_found(goal))?;
        let project = state
            .project(&found.project)
            .ok_or_else(|| crate::crew::directory::project_not_found(&found.project))?;
        let names = || {
            project
                .view
                .members
                .iter()
                .filter(|member| !member.is_lead)
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let member = project.member_named(&new.member).ok_or_else(|| {
            invalid(
                "member",
                "unknown_member",
                format!(
                    "the project has no member {}; its members are: {}",
                    crate::team::stream::clean(&new.member, 40),
                    names()
                ),
            )
        })?;
        if member.is_lead {
            return Err(invalid(
                "member",
                "lead",
                format!("{} leads goals; name one of: {}", member.name, names()),
            ));
        }
        let uses = capacities_named(&project.view, &new.uses)?;
        let open = state
            .tasks
            .values()
            .filter(|task| task.project == found.project)
            .count();
        if open >= MAX_OPEN {
            return Err(invalid(
                "start",
                "too_many",
                format!("the project has {open} open tasks; merge or close some first"),
            ));
        }
        let rank = if new.first {
            first_rank(&state)
        } else {
            let last = state.tasks.values().map(|task| task.rank).max();
            last.unwrap_or(0).saturating_add(1)
        };
        let now = Timestamp::now();
        Ok(Task {
            seq: 0,
            id,
            goal: goal.to_owned(),
            project: found.project.clone(),
            title,
            reference,
            member: Some(member.id.clone()),
            member_name: member.name.clone(),
            worker: member.worker.clone(),
            worker_name: member.worker_name.clone(),
            model: model.or_else(|| member.model.clone()),
            effort: effort.or_else(|| member.effort.clone()),
            tier: tier.or_else(|| member.tier.clone()),
            state: CrewTaskState::Waiting,
            rank,
            question: None,
            stop: None,
            outcome: None,
            summary: None,
            closed: None,
            changes: None,
            depends_on: new.depends_on,
            uses,
            workspace: new.workspace.unwrap_or(CrewWorkspace::Own),
            branch: None,
            base: None,
            worktree: None,
            session: None,
            has_transcript: false,
            is_read_only: false,
            created_at: now,
            started_at: None,
            settled_at: None,
            since: now,
            live: Live::default(),
        })
    }

    /// The dependency is a task of the same project.
    pub(super) async fn known_dependency(
        &self,
        task: &Task,
        dependency: &str,
    ) -> Result<(), ApiError> {
        let unknown = || {
            invalid(
                "depends_on",
                "unknown_task",
                format!("the project has no task {dependency}"),
            )
        };
        let project = self
            .state()
            .tasks
            .get(dependency)
            .map(|found| found.project.clone());
        let project = match project {
            Some(project) => project,
            None => {
                self.closed_task(dependency)
                    .await
                    .map_err(|_| unknown())?
                    .project
            }
        };
        if project == task.project {
            Ok(())
        } else {
            Err(unknown())
        }
    }

    /// Refuses a speed the member's model does not list, when its list is known.
    pub(super) async fn offered_tier(
        &self,
        worker: &TeamMemberRef,
        model: Option<&str>,
        tier: Option<&str>,
    ) -> Result<(), ApiError> {
        let Some(tier) = tier.filter(|tier| *tier != STANDARD_TIER) else {
            return Ok(());
        };
        let listed = match worker {
            TeamMemberRef::Account(_) => Some(Vec::new()),
            TeamMemberRef::Agent(agent) => self.team.agent_tiers(agent, model).await,
        };
        let Some(listed) = listed else { return Ok(()) };
        if listed.iter().any(|found| found.id == tier) {
            return Ok(());
        }
        let known: Vec<&str> = listed.iter().map(|found| found.id.as_str()).collect();
        Err(invalid(
            "tier",
            "not_listed",
            if known.is_empty() {
                "that member's model has no speeds to choose; leave tier out".to_owned()
            } else {
                format!("that member's model lists: {}, default", known.join(", "))
            },
        ))
    }

    /// The speed a run is given: one the model no longer lists is left to Codex itself.
    pub(in crate::crew) async fn tier_for(&self, task: &Task) -> Option<String> {
        let tier = task.tier.as_deref()?;
        let TeamMemberRef::Agent(agent) = &task.worker else {
            return None;
        };
        let listed = self.team.agent_tiers(agent, task.model.as_deref()).await;
        let is_offered = tier == STANDARD_TIER
            || listed.is_none_or(|listed| listed.iter().any(|found| found.id == tier));
        is_offered.then(|| tier.to_owned())
    }

    async fn new_task_id(&self) -> Result<String, ApiError> {
        for _ in 0..8 {
            let id = ids::short(b't', |id| self.state().tasks.contains_key(id))?;
            let wanted = id.clone();
            let is_taken = self
                .store
                .call(move |store| store.is_crew_task_id_taken(&wanted))
                .await?;
            if !is_taken {
                return Ok(id);
            }
        }
        Err(ApiError::internal("could not make an id"))
    }
}

/// The rank ahead of every task there is.
pub(super) fn first_rank(state: &State) -> i64 {
    let first = state.tasks.values().map(|task| task.rank).min();
    first.unwrap_or(0).saturating_sub(1)
}

/// Checks what a task is to wait for and to use, as far as that needs nothing else.
pub(super) fn check_links(depends_on: &[String], uses: &[String]) -> Result<(), ApiError> {
    if depends_on.len() > MAX_LINKS || uses.len() > MAX_LINKS {
        return Err(invalid(
            "depends_on",
            "too_many",
            format!("at most {MAX_LINKS} dependencies, and as many capacities"),
        ));
    }
    for dependency in depends_on {
        if !cm_proto::is_crew_task_id(dependency) {
            return Err(invalid(
                "depends_on",
                "invalid",
                format!(
                    "{} is not a task id; use the ids start and tasks answer with",
                    crate::team::stream::clean(dependency, 40)
                ),
            ));
        }
    }
    Ok(())
}

/// The project's capacities `uses` names, as they are written there.
pub(super) fn capacities_named(
    project: &CrewProject,
    uses: &[String],
) -> Result<Vec<String>, ApiError> {
    uses.iter()
        .map(|name| {
            project
                .capacities
                .iter()
                .find(|capacity| validate::is_same_name(&capacity.name, name))
                .map(|capacity| capacity.name.clone())
                .ok_or_else(|| {
                    let known: Vec<&str> = project
                        .capacities
                        .iter()
                        .map(|capacity| capacity.name.as_str())
                        .collect();
                    invalid(
                        "uses",
                        "unknown_capacity",
                        format!(
                            "the project has no capacity {}; it has: {}",
                            crate::team::stream::clean(name, 40),
                            known.join(", ")
                        ),
                    )
                })
        })
        .collect()
}
