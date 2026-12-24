//! The tasks within [`KEPT_TASK_BYTES`] in all, however much the session runs on the side. Each
//! way of giving memory back goes over the tasks oldest first and stops once they fit: finished
//! tasks give up their older calls, then all their calls and most of their result, then go;
//! only then do running ones give up the same, never going themselves.

use cm_chat_proto::limits::{DESKTOP_TASK_STEPS, KEPT_TASK_BYTES, MAX_LINE_CHARS, cut_chars};

use super::list::Tasks;
use super::{Task, TaskState};

/// What a lean task keeps of its result and of its longer texts.
const LEAN_RESULT_BYTES: usize = 4 * 1024;
const LEAN_TEXT_BYTES: usize = 4 * 1024;
/// The calls a running task keeps once those it made are too many.
const LEAN_STEPS: usize = 10;

fn keep_newest_steps(task: &mut Task, kept: usize) {
    let from = task.steps.len().saturating_sub(kept);
    task.steps.drain(..from);
}

fn cut_text(text: &mut String, chars: usize, bytes: usize) {
    let kept = cut_chars(text, chars);
    let kept = cm_chat_proto::limits::cut_bytes(kept, bytes).len();
    text.truncate(kept);
}

/// Ways to give memory back, in the order they are tried: finished tasks', then dropping
/// finished tasks, then running ones'.
const FINISHED: [fn(&mut Task); 2] = [
    |task| keep_newest_steps(task, DESKTOP_TASK_STEPS),
    |task| {
        task.steps.clear();
        task.cut_result(LEAN_RESULT_BYTES);
    },
];

const RUNNING: [fn(&mut Task); 4] = [
    |task| keep_newest_steps(task, DESKTOP_TASK_STEPS),
    |task| {
        keep_newest_steps(task, LEAN_STEPS);
        task.steps.iter_mut().for_each(super::Step::lean);
    },
    |task| task.cut_result(LEAN_RESULT_BYTES),
    |task| {
        task.steps.clear();
        cut_text(&mut task.title, MAX_LINE_CHARS, LEAN_TEXT_BYTES);
        cut_text(&mut task.detail, MAX_LINE_CHARS, LEAN_TEXT_BYTES);
        cut_text(&mut task.command, usize::MAX, LEAN_TEXT_BYTES);
        cut_text(&mut task.summary, usize::MAX, LEAN_TEXT_BYTES);
    },
];

impl Tasks {
    /// What all the tasks take in memory, about.
    pub(crate) fn bytes(&self) -> usize {
        self.list.iter().map(Task::bytes).sum()
    }

    /// Keeps the tasks within their bound, once something changed since the last time.
    pub(crate) fn fit(&mut self) {
        if !std::mem::take(&mut self.is_changed) {
            return;
        }
        self.fit_within(KEPT_TASK_BYTES);
    }

    pub(super) fn fit_within(&mut self, bound: usize) {
        let mut total = self.bytes();
        for way in FINISHED {
            total = apply(&mut self.list, (total, bound), false, way);
        }
        while total > bound {
            let Some(oldest) = self
                .list
                .iter()
                .position(|task| task.state != TaskState::Running)
            else {
                break;
            };
            total -= self.list.remove(oldest).bytes();
        }
        for way in RUNNING {
            total = apply(&mut self.list, (total, bound), true, way);
        }
    }
}

/// One way over the tasks of one kind, oldest first, until they fit; what they take after.
fn apply(
    list: &mut [Task],
    (mut total, bound): (usize, usize),
    is_running: bool,
    way: fn(&mut Task),
) -> usize {
    for task in list.iter_mut() {
        if total <= bound {
            break;
        }
        if (task.state == TaskState::Running) != is_running {
            continue;
        }
        let before = task.bytes();
        way(task);
        total = total + task.bytes() - before;
    }
    total
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::Timestamp;
    use serde_json::json;

    use super::super::{Step, TaskKind, new_task};
    use super::*;

    fn task(id: &str, state: TaskState, steps: usize) -> Task {
        let mut task = new_task(id, TaskKind::Agent, Some(Timestamp::UNIX_EPOCH));
        task.state = state;
        task.set_result(&"r".repeat(20_000));
        task.steps = (0..steps)
            .map(|index| {
                let input = json!({ "content": "i".repeat(1_000) });
                Step::new(
                    &format!("{id}-{index}"),
                    "Write",
                    input,
                    Timestamp::UNIX_EPOCH,
                )
            })
            .collect();
        task.step_count = u32::try_from(steps).unwrap_or(u32::MAX);
        task
    }

    fn tasks(list: Vec<Task>) -> Tasks {
        Tasks {
            list,
            is_changed: true,
            ..Tasks::default()
        }
    }

    #[test]
    fn leaves_tasks_that_fit_alone() {
        let mut kept = tasks(vec![task("a", TaskState::Done, 60)]);
        let before = kept.list.clone();
        kept.fit();
        assert_eq!(kept.list, before);
        assert!(!kept.is_changed);
    }

    #[test]
    fn gives_up_the_oldest_finished_tasks_calls_then_results_then_the_tasks() {
        let list = vec![
            task("old", TaskState::Done, 60),
            task("run", TaskState::Running, 60),
            task("new", TaskState::Failed, 60),
        ];
        let whole: usize = list.iter().map(Task::bytes).sum();
        let mut fewer = tasks(list.clone());
        fewer.fit_within(whole - 5_000);
        let old = &fewer.list[0];
        assert_eq!((old.steps.len(), old.step_count), (DESKTOP_TASK_STEPS, 60));
        assert_eq!(fewer.list[1].steps.len(), 60);
        assert_eq!(fewer.list[2].steps.len(), 60);
        let mut lean = tasks(list.clone());
        lean.fit_within(whole / 2);
        assert!(lean.bytes() <= whole / 2);
        let old = &lean.list[0];
        assert!(old.steps.is_empty());
        assert_eq!(old.result.len(), LEAN_RESULT_BYTES);
        assert_eq!(old.result_total, Some(20_000));
        assert_eq!(lean.list[1].steps.len(), 60, "running tasks go last");
        let mut gone = tasks(list);
        gone.fit_within(whole / 4);
        assert!(gone.bytes() <= whole / 4);
        let ids: Vec<&str> = gone.list.iter().map(|task| task.id.as_str()).collect();
        assert!(ids.contains(&"run"), "{ids:?}");
        assert!(!ids.contains(&"old"), "{ids:?}");
    }

    #[test]
    fn makes_running_tasks_lean_but_never_drops_them() {
        let list: Vec<Task> = (0..5)
            .map(|index| task(&index.to_string(), TaskState::Running, 200))
            .collect();
        let mut running = tasks(list);
        running.fit_within(10_000);
        assert_eq!(running.list.len(), 5);
        assert!(running.list.iter().all(|task| task.step_count == 200));
        assert!(
            running
                .list
                .iter()
                .all(|task| task.steps.len() <= LEAN_STEPS)
        );
        assert!(running.bytes() <= 10_000 + 5 * LEAN_RESULT_BYTES);
    }
}
