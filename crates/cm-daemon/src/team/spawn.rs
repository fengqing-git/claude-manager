//! Tasks Claude Manager hands out itself (`docs/team-dispatch.md`〈第 2 階段〉, part B2): an
//! integration task for a merge that stopped and a debugging task for failed final checks
//! (asked by part A2), and a review task for cross review (B2's own). They are team tasks like
//! any other, created by `check`, in the goal of the task they come from.

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    TeamJob, TeamJobFlow, TeamMemberRef, TeamNewTask, TeamPriority, TeamRisk, TeamWork,
};

use super::Team;
use super::roles::create::{Dispatch, Handed, NewRoleTask, Spawned};

/// One task to hand out. Text that came from members (reports, findings, check output) is
/// already inside random boundaries, marked as data.
#[derive(Debug, Clone)]
pub(in crate::team) struct SpawnAsk {
    pub(in crate::team) team: String,
    pub(in crate::team) goal: Option<String>,
    /// The repository folder, a path on this computer.
    pub(in crate::team) folder: String,
    /// Kept as the task's `leader` (who handed it out, for display): the task it comes from has
    /// one.
    pub(in crate::team) leader: InstanceId,
    pub(in crate::team) title: String,
    pub(in crate::team) task: String,
    pub(in crate::team) criteria: Option<String>,
    /// Its kind and size; no areas for integration and review tasks.
    pub(in crate::team) work: TeamWork,
    pub(in crate::team) risk: TeamRisk,
    pub(in crate::team) priority: TeamPriority,
    /// The role it goes to (routed as `named`); by its kind when `None` or when the role has
    /// nobody who could take it.
    pub(in crate::team) role: Option<String>,
    /// The commit its worktree starts from.
    pub(in crate::team) base: Option<String>,
    /// A task whose last member it should go to first (continuity, not a pin).
    pub(in crate::team) continues: Option<String>,
    /// The only member who may take it (a review task's reviewer).
    pub(in crate::team) pin: Option<TeamMemberRef>,
    /// What it integrates or reviews.
    pub(in crate::team) flow: TeamJobFlow,
}

impl Team {
    /// Hands out `ask` as a new task of its team, as `create_tasks` would (numbered, routed,
    /// kept, `created.by: check`); the refusal is worded for logs and 監工.
    ///
    /// `continues` scores the member who did that task as continuity (`scheduler::choose`):
    /// an integration task names it in `flow.integrates` too, which is what scoring reads, as
    /// a task's own flow is all the scheduler keeps of where it came from.
    pub(in crate::team) async fn spawn_task(
        self: &Arc<Self>,
        ask: SpawnAsk,
    ) -> Result<TeamJob, String> {
        let SpawnAsk {
            team,
            goal,
            folder,
            leader,
            title,
            task,
            criteria,
            mut work,
            risk,
            priority,
            role,
            base,
            continues,
            pin,
            flow,
        } = ask;
        // Integration and review tasks lock nothing, and name no tasks they never meet.
        if flow.integrates.is_some() || flow.reviews.is_some() {
            work.areas.clear();
        }
        work.no_conflict_with.clear();
        let conversation = match &goal {
            Some(goal) => {
                let goal = goal.clone();
                self.store
                    .call(move |store| store.team_goal(&goal))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|goal| goal.session)
            }
            None => None,
        };
        let new = TeamNewTask {
            title,
            task,
            role,
            criteria,
            priority: Some(priority),
            risk: Some(risk),
            eligibility: None,
            depends_on: Vec::new(),
            base,
            model: None,
            effort: None,
            timeout_minutes: None,
            work: Some(work),
        };
        let dispatch = Dispatch {
            team: team.clone(),
            goal,
            conversation,
            lead: Some(leader),
            by: cm_proto::TeamSpeaker::Check,
            spawned: Some(Spawned {
                flow,
                is_pinned: pin.is_some(),
            }),
        };
        let handed = self
            .hand_out(
                dispatch,
                &folder,
                vec![NewRoleTask {
                    task: new,
                    worker: pin,
                }],
            )
            .await
            .map_err(|problem| {
                tracing::warn!(
                    team,
                    problem,
                    "Claude Manager could not hand out its own task"
                );
                problem
            })?;
        let job = match handed.into_iter().next() {
            Some(Handed::Queued { job, .. }) => *job,
            Some(Handed::Lead { .. }) | None => {
                return Err("Claude Manager could not place its own task".to_owned());
            }
        };
        tracing::info!(
            team,
            job = job.id,
            continues = continues.as_deref().unwrap_or_default(),
            "Claude Manager handed out a task of its own"
        );
        Ok(job)
    }
}
