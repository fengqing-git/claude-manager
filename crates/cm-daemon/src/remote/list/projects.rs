//! The projects of an account's list. Those the computer's sidebar lists under 專案 come first,
//! in its order, each with its top-level conversations. After them come the projects only a
//! pinned conversation is in, or one hanging under another project's: the sidebar lists them in
//! no section and names them only beside such a row (`pinnedWhere`), so they have no
//! conversations of their own, stand out of the order, and are named by their folder.

use std::collections::{HashMap, HashSet};

use cm_remote::api::ListProject;
use cm_remote::api::list_rules::{Tree, project_key, project_names};
use jiff::Timestamp;

use super::ListParts;
use super::build::{name, project_id};

pub(super) struct Projects {
    pub(super) projects: Vec<ListProject>,
    /// Each listed project's top-level rows, by id.
    pub(super) roots: HashMap<String, Vec<usize>>,
    pub(super) paths: HashMap<String, String>,
}

/// What builds them: the tree, each row's project folder and when it changed, and which
/// folders are the accounts' own.
pub(super) struct Inputs<'a> {
    pub(super) parts: &'a ListParts,
    pub(super) tree: &'a Tree,
    pub(super) row_of: &'a HashMap<usize, usize>,
    /// By row.
    pub(super) row_folders: Vec<(&'a str, Timestamp)>,
    pub(super) is_here: &'a dyn Fn(&str) -> bool,
}

/// Folders rows are in that the sidebar lists in no section: in the computer's order of
/// projects, then as the rows have them.
fn unlisted<'a>(inputs: &Inputs<'a>) -> Vec<(String, &'a str)> {
    let listed: HashSet<&str> = inputs
        .tree
        .groups
        .iter()
        .map(|group| group.key.as_str())
        .collect();
    let mut found: Vec<(String, &'a str)> = Vec::new();
    for (folder, _) in &inputs.row_folders {
        let key = project_key(folder);
        if !listed.contains(key.as_str()) && found.iter().all(|(known, _)| *known != key) {
            found.push((key, folder));
        }
    }
    let rank = |key: &str| {
        inputs
            .parts
            .index
            .projects
            .iter()
            .position(|project| project_key(&project.path) == key)
            .unwrap_or(usize::MAX)
    };
    // Stable: folders the index does not know keep the rows' order after the others.
    found.sort_by_key(|(key, _)| rank(key));
    found
}

pub(super) fn projects(inputs: &Inputs<'_>) -> Projects {
    let groups = &inputs.tree.groups;
    let paths: Vec<&str> = groups.iter().map(|group| group.path.as_str()).collect();
    let names = project_names(&paths);
    let mut built = Projects {
        projects: Vec::new(),
        roots: HashMap::new(),
        paths: HashMap::new(),
    };
    for group in groups {
        let id = project_id(&group.key);
        let found = names.get(&group.path);
        let roots: Vec<usize> = group
            .roots
            .iter()
            .filter_map(|root| inputs.row_of.get(root).copied())
            .collect();
        let updated_at = group.updated_at.unwrap_or_else(|| {
            roots
                .iter()
                .map(|row| inputs.row_folders[*row].1)
                .max()
                .unwrap_or(inputs.parts.index.read_at)
        });
        let is_this_computer = (inputs.is_here)(&group.path);
        built.projects.push(ListProject {
            id: id.clone(),
            name: name(&found.map_or_else(String::new, |found| found.name.clone())),
            hint: found
                .and_then(|found| found.hint.as_deref())
                .filter(|_| !is_this_computer)
                .map(name),
            is_this_computer,
            is_linux_only: group.is_linux_only,
            conversations: u32::try_from(roots.len()).unwrap_or(u32::MAX),
            updated_at,
            rev: 0,
        });
        built.roots.insert(id.clone(), roots);
        built.paths.insert(id, group.path.clone());
    }

    let unlisted = unlisted(inputs);
    // Told apart from every project, as the folder names a phone shows side by side; the listed
    // ones keep the names the sidebar gives them.
    let every: Vec<&str> = paths
        .iter()
        .copied()
        .chain(unlisted.iter().map(|(_, folder)| *folder))
        .collect();
    let every_name = project_names(&every);
    for (key, folder) in unlisted {
        let known = inputs
            .parts
            .index
            .projects
            .iter()
            .find(|project| project_key(&project.path) == key);
        let updated_at = known.map_or_else(
            || {
                inputs
                    .row_folders
                    .iter()
                    .filter(|(row_folder, _)| project_key(row_folder) == key)
                    .map(|(_, at)| *at)
                    .max()
                    .unwrap_or(inputs.parts.index.read_at)
            },
            |project| project.updated_at,
        );
        let path = known.map_or(folder, |project| project.path.as_str());
        let found = every_name.get(folder);
        let is_this_computer = (inputs.is_here)(path);
        let id = project_id(&key);
        built.projects.push(ListProject {
            id: id.clone(),
            name: name(&found.map_or_else(String::new, |found| found.name.clone())),
            hint: found
                .and_then(|found| found.hint.as_deref())
                .filter(|_| !is_this_computer)
                .map(name),
            is_this_computer,
            is_linux_only: known.is_some_and(|project| project.is_linux_only),
            conversations: 0,
            updated_at,
            rev: 0,
        });
        built.roots.insert(id.clone(), Vec::new());
        built.paths.insert(id, path.to_owned());
    }
    built
}
