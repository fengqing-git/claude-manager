//! What a task names besides its member: the tasks it waits for, the capacities it takes, the
//! paths it is meant to change, and its place among those that wait.

use cm_proto::{ApiError, CrewProject, MAX_CREW_SCOPE, MAX_CREW_SCOPE_CHARS};

use crate::crew::board::Task;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::scope::paths;
use crate::crew::{Crew, State};

const MAX_LINKS: usize = 50;

impl Crew {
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
}

/// The scope as it is kept: path prefixes without repeats. `roots` are the folders a path given
/// in full starts with.
pub(super) fn checked_scope(scope: &[String], roots: &[String]) -> Result<Vec<String>, ApiError> {
    if scope.len() > MAX_CREW_SCOPE {
        return Err(invalid(
            "scope",
            "too_many",
            format!("scope names at most {MAX_CREW_SCOPE} paths"),
        ));
    }
    let mut kept: Vec<String> = Vec::with_capacity(scope.len());
    for said in scope {
        let line = validate::line("scope", said, MAX_CREW_SCOPE_CHARS)?;
        let path = paths::prefix(&line, roots).map_err(|reason| {
            let shown = crate::team::stream::clean(&line, 80);
            invalid("scope", "invalid", format!("scope {shown}: {reason}"))
        })?;
        if !kept.contains(&path) {
            kept.push(path);
        }
    }
    Ok(kept)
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
