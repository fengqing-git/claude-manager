//! Which tasks a task's `noConflictWith` names (`docs/team-dispatch.md`〈描述欄位〉): tasks of the
//! same team and repository, by id or number, or `#2` for a task of the same call, kept as
//! task ids. Anything else refuses the call.

use super::super::super::board::Board;
use super::super::super::orders::refs::{self, Reference};
use super::super::super::stream;
use super::super::place::QueueKey;

/// One task `noConflictWith` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Named {
    /// A task on the board.
    Task(String),
    /// The task at this place (0-based) of the same call.
    Sibling(usize),
}

/// What `names` stand for, for the task at `at` of a call whose tasks `queued` says are queued;
/// `repository` is where they all work. Without a call (`queued` empty) `#n` is refused.
pub(in crate::team) fn resolve(
    board: &Board,
    queue: &QueueKey,
    repository: &str,
    at: Option<usize>,
    queued: &[bool],
    names: &[String],
) -> Result<Vec<Named>, String> {
    let refused = |name: &str| {
        format!(
            "noConflictWith names {}, which is not a task of this repository",
            stream::clean(name, 20)
        )
    };
    let mut found = Vec::with_capacity(names.len());
    for name in names {
        let named = match refs::parse(name).ok_or_else(|| refused(name))? {
            Reference::Position(position) => {
                let index = position - 1;
                if Some(index) == at || !queued.get(index).copied().unwrap_or(false) {
                    return Err(refused(name));
                }
                Named::Sibling(index)
            }
            Reference::Id(_) | Reference::Number(_) => {
                let id = board.resolve(queue, name).ok_or_else(|| refused(name))?;
                let is_here = board
                    .get(&id)
                    .is_some_and(|entry| entry.job.folder == repository);
                if !is_here {
                    return Err(refused(name));
                }
                Named::Task(id)
            }
        };
        if !found.contains(&named) {
            found.push(named);
        }
    }
    Ok(found)
}

/// The task ids `named` stand for, once the call's tasks have theirs (`ids`, by place).
pub(in crate::team) fn ids(named: &[Named], ids: &[Option<String>], own: &str) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(named.len());
    for one in named {
        let id = match one {
            Named::Task(id) => Some(id.clone()),
            Named::Sibling(index) => ids.get(*index).cloned().flatten(),
        };
        if let Some(id) = id.filter(|id| id != own && !kept.contains(id)) {
            kept.push(id);
        }
    }
    kept
}

// The team fixture's paths are a Mac's.
#[cfg(all(test, unix))]
mod tests {
    use cm_model::InstanceId;
    use cm_proto::TeamJobState;

    use super::*;
    use crate::team::board::tests::entry;
    use crate::team::roles::pack::tests::{TEAM, place};

    fn board() -> Board {
        let (lead, helper) = (InstanceId::generate(), InstanceId::generate());
        let mut board = Board::default();
        for (id, number, folder, team) in [
            ("t0aaa", 1, "/repo", TEAM),
            ("t0bbb", 2, "/other", TEAM),
            ("t0ccc", 3, "/repo", "gzzzzz"),
        ] {
            let mut task = entry(id, lead, helper, TeamJobState::Working);
            task.job.number = number;
            task.job.folder = folder.into();
            let mut place = place(Some("coding"));
            place.team = team.into();
            task.job.place = Some(place);
            board.insert(task);
        }
        board
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn only_tasks_of_the_same_team_and_repository() {
        let board = board();
        let queue = QueueKey::Team(TEAM.into());
        let found = resolve(
            &board,
            &queue,
            "/repo",
            Some(0),
            &[true, true, false],
            &names(&["t0aaa", "T-0001", "#2"]),
        )
        .unwrap();
        assert_eq!(found, [Named::Task("t0aaa".into()), Named::Sibling(1)]);
        for bad in ["t0bbb", "T-0002", "t0ccc", "t0zzz", "#1", "#3", "#9"] {
            let error = resolve(
                &board,
                &queue,
                "/repo",
                Some(0),
                &[true, true, false],
                &names(&[bad]),
            )
            .unwrap_err();
            assert!(
                error.ends_with("which is not a task of this repository"),
                "{bad}: {error}"
            );
        }
        assert!(resolve(&board, &queue, "/repo", None, &[], &names(&["#1"])).is_err());
        let ids = ids(
            &[
                Named::Task("t0aaa".into()),
                Named::Sibling(1),
                Named::Sibling(0),
            ],
            &[Some("t0new".into()), Some("t0two".into())],
            "t0new",
        );
        assert_eq!(ids, ["t0aaa", "t0two"]);
    }
}
