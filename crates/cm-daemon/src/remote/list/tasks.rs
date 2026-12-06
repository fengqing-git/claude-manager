//! What a conversation runs on the side, as its rows show it (`chatTaskRows.ts`): at most six,
//! a subagent's own under it, each level in the order they started. Only what names a task;
//! never what it was given or gave back.

use std::collections::HashMap;

use cm_chat_proto::desktop::{DesktopRunningTask, DesktopTaskKind};
use cm_remote::api::list_rules::{TaskRef, place_tasks};
use cm_remote::api::{ListTask, ListTaskKind, limits};
use cm_remote::fit_text;

use super::build::{TITLE_BYTES, name, non_empty};

fn task_kind(kind: DesktopTaskKind) -> ListTaskKind {
    match kind {
        DesktopTaskKind::Agent => ListTaskKind::Agent,
        DesktopTaskKind::Shell => ListTaskKind::Shell,
        DesktopTaskKind::Monitor => ListTaskKind::Monitor,
        DesktopTaskKind::Workflow => ListTaskKind::Workflow,
        DesktopTaskKind::Other | DesktopTaskKind::Unknown => ListTaskKind::Other,
    }
}

/// A conversation's running tasks as its rows show them: at most six, parents before their own,
/// each one's own oldest first; and how many more.
pub(super) fn tasks_of(tasks: &[DesktopRunningTask]) -> (Vec<ListTask>, u32) {
    let refs: Vec<TaskRef<'_>> = tasks
        .iter()
        .map(|task| TaskRef {
            id: &task.id,
            cli_id: task.cli_id.as_deref(),
            parent: task.parent.as_deref(),
        })
        .collect();
    let (placed, rest) = place_tasks(&refs, limits::MAX_LIST_TASKS);
    let started = |index: usize| {
        tasks[index]
            .started_at
            .map_or(i64::MAX, |at| at.as_millisecond())
    };
    // The sidebar orders a row's tasks by when each started.
    let mut under: HashMap<Option<usize>, Vec<usize>> = HashMap::new();
    for placed in &placed {
        under.entry(placed.under).or_default().push(placed.task);
    }
    for list in under.values_mut() {
        list.sort_by_key(|index| started(*index));
    }
    let mut order = Vec::new();
    let mut stack: Vec<(usize, Option<usize>)> = under
        .get(&None)
        .map(|list| list.iter().rev().map(|task| (*task, None)).collect())
        .unwrap_or_default();
    while let Some((task, parent)) = stack.pop() {
        order.push((task, parent));
        if let Some(list) = under.get(&Some(task)) {
            stack.extend(list.iter().rev().map(|child| (*child, Some(task))));
        }
    }
    let shown = order
        .into_iter()
        .map(|(index, parent)| {
            let task = &tasks[index];
            let title = if task.title.is_empty() {
                &task.detail
            } else {
                &task.title
            };
            ListTask {
                id: name(&task.id),
                kind: task_kind(task.kind),
                name: fit_text(title, TITLE_BYTES),
                agent: non_empty(Some(task.detail.as_str())).map(name),
                tool: task
                    .latest_step
                    .as_ref()
                    .map(|step| name(&step.tool))
                    .filter(|tool| !tool.is_empty()),
                model: task.model.as_deref().map(name),
                started_at: task.started_at,
                under: parent.map(|parent| name(&tasks[parent].id)),
            }
        })
        .collect();
    (shown, u32::try_from(rest).unwrap_or(u32::MAX))
}
