//! What hangs under what, and in which order (`buildSidebarTree` of `sidebarTree.ts`): each
//! conversation under the one it was started from, links that would go round left out; pinned
//! ones at the top; the rest grouped by project folder, the newest first.

use std::collections::HashMap;

use cm_chat_proto::Timestamp;

use super::paths::project_key;

/// One conversation as the tree needs it.
#[derive(Debug, Clone, Copy)]
pub struct TreeChat<'a> {
    pub session: &'a str,
    /// Its project folder: for one in a worktree, the repository's.
    pub project: &'a str,
    /// The session it was started from.
    pub parent: Option<&'a str>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Timestamp,
    /// The computer has not read its record yet, as of a conversation that just started: it
    /// goes first, as a tab the index has not seen does.
    pub is_new: bool,
}

/// A project folder in the computer's order.
#[derive(Debug, Clone, Copy)]
pub struct TreeProject<'a> {
    pub path: &'a str,
    pub is_linux_only: bool,
    pub updated_at: Timestamp,
}

/// The conversations placed, each by its index in what was given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    /// Pinned top-level conversations, in the order they were pinned.
    pub pinned: Vec<usize>,
    pub groups: Vec<TreeGroup>,
    /// What each hangs under.
    pub parent: Vec<Option<usize>>,
    /// What hangs under each, in the order they started.
    pub children: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeGroup {
    /// [`project_key`] of its folder.
    pub key: String,
    pub path: String,
    pub is_linux_only: bool,
    /// None for a folder only new conversations know of.
    pub updated_at: Option<Timestamp>,
    /// Its top-level conversations, newest first.
    pub roots: Vec<usize>,
}

fn millis(at: Option<Timestamp>) -> i64 {
    at.map_or(0, |at| at.as_millisecond())
}

fn would_loop(child: usize, parent: usize, parent_of: &[Option<usize>]) -> bool {
    let mut seen = vec![false; parent_of.len()];
    let mut at = Some(parent);
    while let Some(here) = at {
        if here == child || seen[here] {
            return true;
        }
        seen[here] = true;
        at = parent_of[here];
    }
    false
}

/// `pins` gives each pinned session its rank among the pinned. A conversation given twice is
/// taken once, the first time.
pub fn build_tree(
    chats: &[TreeChat<'_>],
    projects: &[TreeProject<'_>],
    pins: &HashMap<&str, usize>,
) -> Tree {
    let mut by_session: HashMap<&str, usize> = HashMap::new();
    let mut kept = Vec::new();
    for (index, chat) in chats.iter().enumerate() {
        if !by_session.contains_key(chat.session) {
            by_session.insert(chat.session, index);
            kept.push(index);
        }
    }
    let mut parent_of: Vec<Option<usize>> = vec![None; chats.len()];
    for &index in &kept {
        let parent = chats[index]
            .parent
            .and_then(|parent| by_session.get(parent).copied());
        if let Some(parent) = parent
            && !would_loop(index, parent, &parent_of)
        {
            parent_of[index] = Some(parent);
        }
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); chats.len()];
    let mut roots = Vec::new();
    for &index in &kept {
        match parent_of[index] {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }
    // Sub-sessions in the order they started; one whose start is unknown after them.
    let started = |index: usize| match millis(chats[index].created_at) {
        0 => i64::MAX,
        at => at,
    };
    for list in &mut children {
        list.sort_by_key(|index| started(*index));
    }

    let mut pinned = Vec::new();
    let mut grouped: Vec<(String, &str, Vec<usize>)> = Vec::new();
    for index in roots {
        if pins.contains_key(chats[index].session) {
            pinned.push(index);
            continue;
        }
        let key = project_key(chats[index].project);
        match grouped.iter_mut().find(|(known, _, _)| *known == key) {
            Some((_, _, list)) => list.push(index),
            None => grouped.push((key, chats[index].project, vec![index])),
        }
    }
    pinned.sort_by_key(|index| pins.get(chats[*index].session).copied().unwrap_or(0));
    // New ones first, in the order given; then the newest activity.
    let order = |index: usize| {
        if chats[index].is_new {
            i64::MIN
        } else {
            -millis(Some(chats[index].updated_at))
        }
    };
    for (_, _, list) in &mut grouped {
        list.sort_by_key(|index| order(*index));
    }

    let known: Vec<(String, &TreeProject<'_>)> = projects
        .iter()
        .map(|project| (project_key(project.path), project))
        .collect();
    let find = |key: &str| {
        known
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, project)| *project)
    };
    let mut keys: Vec<String> = grouped
        .iter()
        .filter(|(key, _, _)| find(key).is_none())
        .map(|(key, _, _)| key.clone())
        .collect();
    for (key, _) in &known {
        if grouped.iter().any(|(grouped, _, _)| grouped == key) && !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    let groups = keys
        .into_iter()
        .filter_map(|key| {
            let at = grouped.iter().position(|(known, _, _)| *known == key)?;
            let (key, first_path, roots) = grouped[at].clone();
            let project = find(&key);
            Some(TreeGroup {
                path: project
                    .map_or(first_path, |project| project.path)
                    .to_owned(),
                is_linux_only: project.is_some_and(|project| project.is_linux_only),
                updated_at: project.map(|project| project.updated_at),
                key,
                roots,
            })
        })
        .collect();
    Tree {
        pinned,
        groups,
        parent: parent_of,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + seconds).unwrap()
    }

    fn chat<'a>(
        session: &'a str,
        project: &'a str,
        parent: Option<&'a str>,
        updated: i64,
    ) -> TreeChat<'a> {
        TreeChat {
            session,
            project,
            parent,
            created_at: Some(at(updated)),
            updated_at: at(updated),
            is_new: false,
        }
    }

    #[test]
    fn links_that_go_round_are_left_out() {
        let chats = [
            chat("a", "/p", Some("c"), 3),
            chat("b", "/p", Some("a"), 2),
            chat("c", "/p", Some("b"), 1),
            chat("d", "/p", Some("d"), 0),
        ];
        let tree = build_tree(&chats, &[], &HashMap::new());
        assert_eq!(tree.parent, [Some(2), Some(0), None, None]);
        assert_eq!(tree.groups[0].roots, [2, 3]);
        assert_eq!(tree.children[2], [0]);
        assert_eq!(tree.children[0], [1]);
    }

    #[test]
    fn pinned_ones_leave_their_project_and_projects_keep_the_computers_order() {
        let chats = [
            chat("a", "/one", None, 5),
            chat("b", "/two/", None, 4),
            chat("c", "/two", None, 9),
            chat("d", "/new", None, 1),
        ];
        let projects = [
            TreeProject {
                path: "/two",
                is_linux_only: true,
                updated_at: at(9),
            },
            TreeProject {
                path: "/one",
                is_linux_only: false,
                updated_at: at(5),
            },
        ];
        let pins = HashMap::from([("a", 0)]);
        let tree = build_tree(&chats, &projects, &pins);
        assert_eq!(tree.pinned, [0]);
        let groups: Vec<(&str, &[usize])> = tree
            .groups
            .iter()
            .map(|group| (group.path.as_str(), group.roots.as_slice()))
            .collect();
        assert_eq!(groups, [("/new", &[3][..]), ("/two", &[2, 1][..])]);
        assert!(tree.groups[1].is_linux_only);
    }
}
