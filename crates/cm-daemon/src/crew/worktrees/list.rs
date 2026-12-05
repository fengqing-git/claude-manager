//! Which worktrees Claude Manager named are in a project's repositories, and what each is: a
//! task's, a goal's, a spare, or one nothing knows. Folders are read on this computer; no git
//! runs.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use cm_proto::{
    ApiError, CrewClosedHow, CrewLandingState, CrewTaskState, CrewWorkspace, CrewWorktreeEntry,
    CrewWorktreeState, CrewWorktrees, MAX_CREW_TASK_PAGE, MAX_CREW_WORKTREES,
};
use cm_store::{CrewTaskRecord, FolderRecord};
use jiff::Timestamp;

use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::git::{Managed, branch_on_disk, managed};
use crate::crew::handin::is_pending;

/// What a goal's worktree is.
#[derive(Debug, Clone)]
pub(super) struct GoalOwner {
    pub(super) goal: String,
    pub(super) project: String,
    pub(super) title: String,
    pub(super) branch: Option<String>,
    pub(super) path: PathBuf,
    pub(super) is_archived: bool,
    pub(super) is_landed: bool,
}

#[derive(Debug, Clone)]
pub(super) enum Owner {
    Task(Box<Task>),
    Goal(GoalOwner),
    /// A closed task of before the rewrite.
    Old {
        task: String,
        title: String,
    },
    Spare,
    Unknown,
}

/// One worktree folder of the project's.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub(super) path: PathBuf,
    pub(super) repository: PathBuf,
    /// A folder of the project's or a goal's in the repository, which git is let into.
    pub(super) folder: PathBuf,
    pub(super) owner: Owner,
    pub(super) branch: Option<String>,
    changed: Option<SystemTime>,
}

/// What is known of worktrees before the folders are read.
struct Known {
    project: String,
    /// Of every project, open ones first.
    tasks: Vec<Task>,
    goals: Vec<GoalOwner>,
    /// The project's of before the rewrite: task, title, worktree.
    old: Vec<(String, String, PathBuf)>,
    /// The project's folders and its goals'.
    folders: Vec<PathBuf>,
    shared: Vec<FolderRecord>,
    project_folders: Vec<String>,
}

/// `<repository>/.claude/worktrees/<name>`.
fn repository_of(worktree: &Path) -> Option<PathBuf> {
    let worktrees = worktree.parent()?;
    let claude = worktrees.parent()?;
    (worktrees.ends_with("worktrees") && claude.ends_with(".claude"))
        .then(|| claude.parent().map(Path::to_owned))?
}

/// Reads the folders and matches each with what is known. Blocking.
fn look(known: Known) -> Vec<Found> {
    let mut owners: HashMap<PathBuf, (bool, Owner)> = HashMap::new();
    for task in known.tasks {
        if let Some(path) = task.worktree.clone()
            && task.workspace == CrewWorkspace::Own
        {
            let is_ours = task.project == known.project;
            owners
                .entry(PathBuf::from(path))
                .or_insert_with(|| (is_ours, Owner::Task(Box::new(task))));
        }
    }
    for (task, title, path) in known.old {
        owners
            .entry(path)
            .or_insert((true, Owner::Old { task, title }));
    }
    for goal in known.goals {
        let is_ours = goal.project == known.project;
        owners
            .entry(goal.path.clone())
            .or_insert((is_ours, Owner::Goal(goal)));
    }
    let mut repositories: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for folder in &known.folders {
        let place = crate::team::folders::team_place(folder, &known.shared, &known.project_folders);
        if let Ok(repository) = place {
            repositories
                .entry(repository)
                .or_insert_with(|| folder.clone());
        }
    }
    // Where what is the project's own was made, whatever its folders are now.
    for (path, (is_ours, _)) in &owners {
        if *is_ours && let Some(repository) = repository_of(path) {
            repositories.entry(repository.clone()).or_insert(repository);
        }
    }
    let mut found = Vec::new();
    for (repository, folder) in repositories {
        for Managed {
            path,
            is_spare,
            changed,
        } in managed(&repository)
        {
            let owner = match owners.remove(&path) {
                Some((false, _)) => continue,
                Some((true, owner)) => owner,
                None if is_spare => Owner::Spare,
                None => Owner::Unknown,
            };
            let branch = match &owner {
                Owner::Task(task) => task.branch.clone(),
                Owner::Goal(goal) => goal.branch.clone(),
                Owner::Old { .. } | Owner::Unknown => branch_on_disk(&repository, &path),
                Owner::Spare => None,
            };
            found.push(Found {
                path,
                repository: repository.clone(),
                folder: folder.clone(),
                owner,
                branch,
                changed,
            });
            if found.len() >= MAX_CREW_WORKTREES {
                return found;
            }
        }
    }
    found
}

/// The entry the app shows.
pub(super) fn entry(found: &Found, bytes: Option<u64>) -> CrewWorktreeEntry {
    let mut entry = CrewWorktreeEntry {
        path: found.path.display().to_string(),
        branch: found.branch.clone(),
        task: None,
        goal: None,
        title: None,
        state: CrewWorktreeState::Unknown,
        is_merged: false,
        bytes,
        changed_at: found.changed.and_then(|at| Timestamp::try_from(at).ok()),
    };
    match &found.owner {
        Owner::Task(task) => {
            let closed = task.closed.as_ref();
            entry.is_merged = closed.is_some_and(|closed| closed.how == CrewClosedHow::Merged);
            entry.state = match closed {
                Some(_) if entry.is_merged => CrewWorktreeState::Merged,
                Some(closed) if closed.keeps_worktree => CrewWorktreeState::Kept,
                Some(_) => CrewWorktreeState::Done,
                None if is_pending(task) => CrewWorktreeState::HandIn,
                None if task.state == CrewTaskState::Done => CrewWorktreeState::Done,
                None => CrewWorktreeState::Active,
            };
            entry.task = Some(task.id.clone());
            entry.goal = Some(task.goal.clone());
            entry.title = Some(task.title.clone());
            entry.changed_at = Some(task.since);
        }
        Owner::Goal(goal) => {
            entry.state = if goal.is_archived {
                CrewWorktreeState::Done
            } else {
                CrewWorktreeState::Active
            };
            entry.is_merged = goal.is_landed;
            entry.goal = Some(goal.goal.clone());
            entry.title = Some(goal.title.clone());
        }
        Owner::Old { task, title } => {
            entry.state = CrewWorktreeState::Done;
            entry.task = Some(task.clone());
            entry.title = Some(title.clone());
        }
        Owner::Spare => entry.state = CrewWorktreeState::Spare,
        Owner::Unknown => {}
    }
    entry
}

impl Crew {
    /// Every worktree of the project's repositories that Claude Manager named.
    pub(super) async fn found_worktrees(&self, project: &str) -> Result<Vec<Found>, ApiError> {
        let project_folders = self.project(project)?.view.folders;
        let wanted = project.to_owned();
        let (records, old, shared) = self
            .store
            .call(move |store| {
                let mut records: Vec<CrewTaskRecord> = Vec::new();
                loop {
                    let after = records.last().map_or(0, |record| record.seq);
                    let page = store.crew_tasks_with_worktrees(after, MAX_CREW_TASK_PAGE)?;
                    if page.is_empty() {
                        break;
                    }
                    records.extend(page);
                }
                let (old, _) = store.crew_old_worktrees(&wanted, MAX_CREW_TASK_PAGE)?;
                Ok((records, old, store.list_folders()?))
            })
            .await?;
        let known = {
            let state = self.state();
            let mut tasks: Vec<Task> = state.tasks.values().cloned().collect();
            tasks.extend(records.into_iter().filter_map(Task::from_record));
            let goals = state
                .goals
                .values()
                .filter_map(|goal| {
                    Some(GoalOwner {
                        goal: goal.id.clone(),
                        project: goal.project.clone(),
                        title: goal.title.clone(),
                        branch: goal.branch.clone(),
                        path: PathBuf::from(goal.worktree.as_ref()?),
                        is_archived: goal.is_archived,
                        is_landed: goal.landing.as_ref().is_some_and(|landing| {
                            landing.state == CrewLandingState::Landed && landing.ahead == 0
                        }),
                    })
                })
                .collect();
            let mut folders: Vec<PathBuf> = project_folders.iter().map(PathBuf::from).collect();
            folders.extend(
                state
                    .goals
                    .values()
                    .filter(|goal| goal.project == project)
                    .map(|goal| PathBuf::from(&goal.folder)),
            );
            Known {
                project: project.to_owned(),
                tasks,
                goals,
                old: old
                    .into_iter()
                    .map(|old| (old.id, old.title, PathBuf::from(old.worktree)))
                    .collect(),
                folders,
                shared,
                project_folders,
            }
        };
        tokio::task::spawn_blocking(move || look(known))
            .await
            .map_err(|_| ApiError::internal("the worktrees could not be read"))
    }

    /// `crew.worktrees`.
    pub(in crate::crew) async fn worktrees(
        self: &Arc<Self>,
        project: &str,
    ) -> Result<CrewWorktrees, ApiError> {
        let found = self.found_worktrees(project).await?;
        let paths: Vec<PathBuf> = found.iter().map(|each| each.path.clone()).collect();
        let (sizes, is_measuring) = self.worktrees.sizes.look(&paths);
        Ok(CrewWorktrees {
            project: project.to_owned(),
            items: found
                .iter()
                .map(|each| entry(each, sizes.get(&each.path).copied()))
                .collect(),
            is_measuring,
        })
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn only_a_worktree_folder_has_a_repository() {
        let found = repository_of(Path::new("/r/.claude/worktrees/cm-a"));
        assert_eq!(found.as_deref(), Some(Path::new("/r")));
        for other in ["/r/.claude/cm-a", "/r/worktrees/cm-a", "/cm-a"] {
            assert_eq!(repository_of(Path::new(other)), None, "{other}");
        }
    }
}
