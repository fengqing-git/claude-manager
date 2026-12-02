//! Changing what a task that has not gone on yet waits for.

use std::collections::HashSet;
use std::sync::Arc;

use cm_proto::{ApiError, CrewTask, CrewTaskState};

use super::hand_out::{capacities_named, check_links, first_rank};
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::invalid;
use crate::crew::persist::{refused, task_not_found};
use crate::crew::{Crew, State};

/// What changes; nothing else does.
#[derive(Debug, Default)]
pub(in crate::crew) struct Change {
    pub(in crate::crew) depends_on: Option<Vec<String>>,
    pub(in crate::crew) uses: Option<Vec<String>>,
    /// Ahead of everything that waits.
    pub(in crate::crew) first: bool,
}

impl Crew {
    pub(in crate::crew) async fn update_task(
        self: &Arc<Self>,
        id: &str,
        change: Change,
    ) -> Result<CrewTask, ApiError> {
        self.must_be_open(id).await?;
        self.not_closing(id)?;
        check_links(
            change.depends_on.as_deref().unwrap_or_default(),
            change.uses.as_deref().unwrap_or_default(),
        )?;
        let task = self
            .state()
            .tasks
            .get(id)
            .cloned()
            .ok_or_else(|| task_not_found(id))?;
        for dependency in change.depends_on.iter().flatten() {
            if dependency == id {
                return Err(invalid(
                    "depends_on",
                    "circle",
                    "a task cannot wait for itself",
                ));
            }
            self.known_dependency(&task, dependency).await?;
        }
        {
            let mut state = self.state();
            if let Some(depends_on) = &change.depends_on
                && waits_for(&state, depends_on, id)
            {
                return Err(invalid(
                    "depends_on",
                    "circle",
                    "those tasks wait for this one, so neither would ever start",
                ));
            }
            let uses = match &change.uses {
                None => None,
                Some(uses) => {
                    let project = state
                        .project(&task.project)
                        .ok_or_else(|| crate::crew::directory::project_not_found(&task.project))?;
                    Some(capacities_named(&project.view, uses)?)
                }
            };
            let rank = change.first.then(|| first_rank(&state));
            let found = state.tasks.get_mut(id).ok_or_else(|| task_not_found(id))?;
            if !matches!(found.state, CrewTaskState::Waiting | CrewTaskState::Stopped) {
                return Err(refused(&Refused(
                    "only a task that waits or is stopped can be changed like this",
                )));
            }
            if let Some(depends_on) = change.depends_on {
                found.depends_on = depends_on;
            }
            if let Some(uses) = uses {
                found.uses = uses;
            }
            if let Some(rank) = rank {
                found.rank = rank;
            }
        }
        self.keep(id).await;
        if let Err(error) = self.recall_closed().await {
            tracing::warn!(task = id, code = %error.code, "could not read how the tasks it waits for were closed");
        }
        self.pass().await;
        self.task_view(id).await
    }
}

/// Whether one of `tasks` waits for `id`, itself or through others.
fn waits_for(state: &State, tasks: &[String], id: &str) -> bool {
    let mut left: Vec<&str> = tasks.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    while let Some(next) = left.pop() {
        if next == id {
            return true;
        }
        if seen.insert(next)
            && let Some(task) = state.tasks.get(next)
        {
            left.extend(task.depends_on.iter().map(String::as_str));
        }
    }
    false
}
