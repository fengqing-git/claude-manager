//! What changed between two builds of one list, and the revisions that say so: a row or a
//! project keeps the revision it last changed at, so a phone keeps whichever copy is newer.

use std::collections::HashSet;

use cm_remote::api::{ListChange, ListChat, ListProject};

use super::build::Built;

fn same_row(first: &ListChat, second: &ListChat) -> bool {
    ListChat {
        rev: 0,
        ..first.clone()
    } == ListChat {
        rev: 0,
        ..second.clone()
    }
}

fn same_project(first: &ListProject, second: &ListProject) -> bool {
    ListProject {
        rev: 0,
        ..first.clone()
    } == ListProject {
        rev: 0,
        ..second.clone()
    }
}

/// Gives `next` its revisions against `last` (none: everything is new at `revision`), and says
/// what changed; nothing when nothing did, and then `next` keeps `last`'s revision.
pub(crate) fn settle(next: &mut Built, last: Option<&Built>, revision: u64) -> Vec<ListChange> {
    let Some(last) = last else {
        next.revision = revision;
        for row in &mut next.rows {
            row.rev = revision;
        }
        for project in &mut next.projects {
            project.rev = revision;
        }
        return Vec::new();
    };
    let mut changes = Vec::new();
    if next.summary != last.summary {
        changes.push(ListChange::Summary {
            summary: next.summary.clone(),
        });
    }
    let ids = |built: &Built| -> Vec<String> {
        built
            .projects
            .iter()
            .map(|project| project.id.clone())
            .collect()
    };
    let every = ids(next);
    let kept: HashSet<&String> = every.iter().collect();
    for project in &mut next.projects {
        match last.project(&project.id) {
            Some(before) if same_project(before, project) => project.rev = before.rev,
            _ => {
                project.rev = revision;
                changes.push(ListChange::Project {
                    project: Box::new(project.clone()),
                });
            }
        }
    }
    for gone in ids(last).iter().filter(|id| !kept.contains(id)) {
        changes.push(ListChange::ProjectRemoved {
            project: gone.clone(),
        });
    }
    // The order is of the projects the sidebar lists; one only pinned rows are in stands out.
    let order = |built: &Built| -> Vec<String> {
        built.listed().map(|project| project.id.clone()).collect()
    };
    if order(next) != order(last) {
        changes.push(ListChange::Order {
            projects: order(next),
        });
    }
    for row in &mut next.rows {
        match last.row(&row.chat.session) {
            Some(before) if same_row(before, row) => row.rev = before.rev,
            _ => {
                row.rev = revision;
                changes.push(ListChange::Row {
                    row: Box::new(row.clone()),
                });
            }
        }
    }
    for gone in last
        .rows
        .iter()
        .filter(|row| !next.by_session.contains_key(&row.chat.session))
    {
        changes.push(ListChange::RowRemoved {
            session: gone.chat.session.clone(),
        });
    }
    next.revision = if changes.is_empty() {
        last.revision
    } else {
        revision
    };
    changes
}
