//! Which of a conversation's running tasks its rows show (`placeTasks` of `chatTaskRows.ts`).

/// Enough of a running task to place its row.
#[derive(Debug, Clone, Copy)]
pub struct TaskRef<'a> {
    pub id: &'a str,
    /// What the CLI calls it.
    pub cli_id: Option<&'a str>,
    /// The `cli_id` of the subagent that started it.
    pub parent: Option<&'a str>,
}

/// One row: the task, by its place in what was given, and the task it shows under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlacedTask {
    pub task: usize,
    pub under: Option<usize>,
}

/// The rows a conversation's running tasks take, parents before their own, in the order given
/// (oldest first) each: at most `max`, and how many more there are. A child never shows without
/// its parent.
pub fn place_tasks(tasks: &[TaskRef<'_>], max: usize) -> (Vec<PlacedTask>, usize) {
    let mut by_cli: Vec<(&str, usize)> = Vec::new();
    for (index, task) in tasks.iter().enumerate() {
        if let Some(cli) = task.cli_id.filter(|cli| !cli.is_empty())
            && !by_cli.iter().any(|(known, _)| *known == cli)
        {
            by_cli.push((cli, index));
        }
    }
    let parent_of = |index: usize| -> Option<usize> {
        let parent = tasks[index].parent.filter(|parent| !parent.is_empty())?;
        by_cli
            .iter()
            .find(|(cli, _)| *cli == parent)
            .map(|(_, found)| *found)
            .filter(|found| *found != index)
    };
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); tasks.len()];
    let mut roots = Vec::new();
    for index in 0..tasks.len() {
        match parent_of(index) {
            Some(parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }
    let mut order = Vec::new();
    let mut seen = vec![false; tasks.len()];
    let mut visit = |start: usize, order: &mut Vec<PlacedTask>| {
        let mut stack = vec![(start, None)];
        while let Some((index, under)) = stack.pop() {
            if seen[index] {
                continue;
            }
            seen[index] = true;
            order.push(PlacedTask { task: index, under });
            for child in children[index].iter().rev() {
                stack.push((*child, Some(index)));
            }
        }
    };
    for root in roots {
        visit(root, &mut order);
    }
    // Tasks that only start one another, which no CLI does: each right under the conversation.
    for index in 0..tasks.len() {
        visit(index, &mut order);
    }
    let rest = order.len().saturating_sub(max);
    order.truncate(max);
    (order, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task<'a>(id: &'a str, cli: Option<&'a str>, parent: Option<&'a str>) -> TaskRef<'a> {
        TaskRef {
            id,
            cli_id: cli,
            parent,
        }
    }

    #[test]
    fn a_subagents_own_follow_it_and_the_rest_are_counted() {
        let tasks = [
            task("a", Some("A"), None),
            task("b", Some("B"), None),
            task("a1", Some("A1"), Some("A")),
            task("a1x", None, Some("A1")),
            task("c", None, None),
            task("d", None, None),
            task("e", None, None),
        ];
        let (placed, rest) = place_tasks(&tasks, 6);
        let order: Vec<(&str, Option<&str>)> = placed
            .iter()
            .map(|placed| {
                (
                    tasks[placed.task].id,
                    placed.under.map(|under| tasks[under].id),
                )
            })
            .collect();
        assert_eq!(
            order,
            [
                ("a", None),
                ("a1", Some("a")),
                ("a1x", Some("a1")),
                ("b", None),
                ("c", None),
                ("d", None)
            ]
        );
        assert_eq!(rest, 1);
    }

    #[test]
    fn tasks_that_start_one_another_still_show_once() {
        let tasks = [
            task("a", Some("A"), Some("B")),
            task("b", Some("B"), Some("A")),
            task("self", Some("S"), Some("S")),
        ];
        let (placed, rest) = place_tasks(&tasks, 6);
        assert_eq!(placed.len(), 3);
        assert_eq!(rest, 0);
        assert_eq!(
            placed[0],
            PlacedTask {
                task: 2,
                under: None
            }
        );
    }
}
