//! The subagents of a conversation, for the desktop's panel. `agy` says when one is sent off, and
//! which calls it makes: these bear its id before their own (`<subagent>:<call>`). Nobody hears
//! whose id that is, so of several that were sent off none is called by a name that may be
//! another's. Nor does anybody hear what one says, or that it is done: they are taken to be when
//! the model was called on again as often, and at the latest when the turn is over.

use std::collections::{BTreeMap, BTreeSet};

use cm_chat_proto::{Timestamp, ToolState};
use serde_json::Value;

use super::call::{Call, Stage};
use super::rows::{Left, known, row_of};
use super::wire::list;
use crate::conversation::tasks::{Step, Task, TaskKind, TaskState, new_task};
use crate::conversation::turn::millis_between;

pub(crate) const SENDS_OFF: &str = "invoke_subagent";
/// The model lists them with it as well, or ends some, or all.
pub(crate) const MANAGES: &str = "manage_subagents";
/// Between the names one may have.
const OR: &str = " / ";
const MAX_SUBAGENTS: usize = 200;
/// One that nobody heard of for so long may be done: the model does not always say a word then.
const AT_WORK_MS: u64 = 600_000;

#[derive(Debug, Clone, Default)]
pub(crate) struct Subagents {
    /// Their `cli_id` is `agy`'s, once a call of theirs told it.
    tasks: Vec<Task>,
    /// The names each may have been sent off under, by its task.
    names: BTreeMap<String, Vec<String>>,
    /// The tasks that are known to be called what they are.
    certain: BTreeSet<String>,
    /// Those taken to be done though nothing said so of them: they, or what they sent off, may be
    /// heard of yet.
    counted: BTreeSet<String>,
    /// The calls of theirs that are not over.
    open: Vec<Call>,
    /// How many may be at work, as far as the model spoke up for no other reason.
    out: usize,
    heard_at: Option<Timestamp>,
}

impl Subagents {
    pub(crate) fn tasks(&self) -> &[Task] {
        &self.tasks
    }

    /// The conversation sends one off, in the row `row`, or could not.
    pub(crate) fn sent_off(&mut self, call: &Call, row: &str, servers: &[String]) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == row) {
            if call.stage == Stage::Failed && task.state == TaskState::Running {
                end(
                    task,
                    TaskState::Failed,
                    call.ended_at.unwrap_or(call.started_at),
                );
                self.out = self.out.saturating_sub(1);
            }
            return;
        }
        self.out += 1;
        self.heard_at = Some(call.started_at);
        let input = known(call, servers).input;
        let word = |key: &str| {
            let word = input.get(key).and_then(Value::as_str);
            word.unwrap_or_default().trim().to_owned()
        };
        let task = Task {
            title: word("description"),
            detail: word("subagent_type"),
            is_background: true,
            ..new_task(row, TaskKind::Agent, Some(call.started_at))
        };
        self.names.insert(row.to_owned(), vec![task.title.clone()]);
        self.add(task);
    }

    fn add(&mut self, task: Task) {
        if self.tasks.len() >= MAX_SUBAGENTS {
            let gone = self.tasks.remove(0).id;
            self.names.remove(&gone);
            self.certain.remove(&gone);
            self.counted.remove(&gone);
        }
        self.tasks.push(task);
    }

    /// Which of them has the id `agent`. A new one is of the first that none is known of yet; where
    /// there are several, nobody can say which of them, and all go by all their names. None where
    /// all are known: another one sent it off.
    fn place_of(&mut self, agent: &str) -> Option<usize> {
        let is_it = |task: &Task| task.cli_id.as_deref() == Some(agent);
        if let Some(place) = self.tasks.iter().position(is_it) {
            return Some(place);
        }
        let is_at_work = |task: &Task| task.state == TaskState::Running;
        let may_work = |task: &&Task| is_at_work(task) || self.counted.contains(&task.id);
        let known = self.tasks.iter().filter(may_work);
        let known = known.filter_map(|task| self.names.get(&task.id));
        let all: BTreeSet<&String> = known.flatten().collect();
        // Any of them may have sent off its own, which works for it: of that nobody hears.
        let is_certain = all.len() == 1;
        let mut free = self.free(is_at_work);
        if free.is_empty() {
            free = self.free(|task| self.counted.contains(&task.id));
        }
        let first = *free.first()?;
        let mut names: Vec<String> = Vec::new();
        for place in &free {
            let known = self.names.get(&self.tasks[*place].id);
            for name in known.into_iter().flatten() {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        if names.len() > 1 {
            for place in free {
                let task = &mut self.tasks[place];
                task.title = names.join(OR);
                task.detail.clear();
                self.names.insert(task.id.clone(), names.clone());
            }
        } else if is_certain {
            self.certain.insert(self.tasks[first].id.clone());
        }
        self.tasks[first].cli_id = Some(agent.to_owned());
        Some(first)
    }

    /// The places of those `among` which no id is known of.
    fn free(&self, among: impl Fn(&Task) -> bool) -> Vec<usize> {
        let tasks = self.tasks.iter().enumerate();
        let free = tasks.filter(|(_, task)| task.cli_id.is_none() && among(task));
        free.map(|(place, _)| place).collect()
    }

    /// What it is called, or the one it works for, empty where that is not known for sure; none for
    /// a call of the conversation's own.
    pub(crate) fn name_of(&mut self, call: &Call) -> Option<String> {
        let agent = call.subagent()?.to_owned();
        let place = self.place_of(&agent);
        let task = place.map(|place| &self.tasks[place]);
        let certain = task.filter(|task| self.certain.contains(&task.id));
        Some(certain.map_or_else(String::new, |task| task.title.clone()))
    }

    /// A call one of them makes, as `told` changes it. `in_turn`: they may be at work.
    pub(crate) fn on_call(
        &mut self,
        told: &Value,
        at: Timestamp,
        servers: &[String],
        in_turn: bool,
    ) {
        let Some(new) = Call::new(told, at) else {
            return;
        };
        let known = self.open.iter().position(|open| open.id == new.id);
        let begins = known.is_none() && new.stage == Stage::Open;
        // Behind a stop nothing of theirs begins any more: that was on its way.
        let may_run = begins && (in_turn || self.out > 0 || !self.counted.is_empty());
        self.heard_at = Some(at);
        if may_run {
            self.out = self.out.max(1);
        }
        let call = match known {
            Some(place) => {
                let mut call = self.open.remove(place);
                call.take(told, at);
                call
            }
            None => new,
        };
        if let Some(agent) = call.subagent().map(str::to_owned) {
            let place = match self.place_of(&agent) {
                Some(place) => place,
                None if may_run => {
                    self.add(Task {
                        cli_id: Some(agent.clone()),
                        is_background: true,
                        ..new_task(&agent, TaskKind::Agent, Some(at))
                    });
                    self.tasks.len() - 1
                }
                None => return,
            };
            let task = &mut self.tasks[place];
            if may_run && task.state != TaskState::Running {
                // It was not done after all, or was given more to do.
                task.state = TaskState::Running;
                task.is_end_untold = false;
                task.ended_at = None;
                self.counted.remove(&task.id);
            }
            let (row, _) = row_of(&call, &call.id, servers, Left::Running);
            let step = Step::new(
                &call.id,
                &row.name,
                row.input.clone().unwrap_or_default(),
                call.started_at,
            );
            let output = row.output.unwrap_or_default();
            let mut step = match call.ended_at {
                Some(at) if call.is_over() => step.ended((row.state, &output), at),
                _ => step,
            };
            step.is_refused = row.is_refused;
            if task.state != TaskState::Running && step.state == ToolState::Running {
                // It was stopped, and this was on its way.
                step.state = ToolState::Stopped;
                step.ended_at = Some(at);
            }
            task.put_step(step);
        }
        if call.stage == Stage::Open {
            self.open.push(call);
        }
    }

    /// The model was called on and nothing says why: one of them is done, or several. Which one is
    /// only known with the last of them. Whether any changed.
    pub(crate) fn one_is_done(&mut self, now: Timestamp) -> bool {
        self.out = self.out.saturating_sub(1);
        if self.open.iter().any(|call| self.is_at_work(call)) {
            // Something else had the model called on.
            self.out = self.out.max(1);
        }
        if self.out > 0 {
            return false;
        }
        let running = self.tasks.iter_mut();
        let running = running.filter(|task| task.state == TaskState::Running);
        let mut has_changed = false;
        for task in running {
            end(task, TaskState::Done, now);
            task.is_end_untold = true;
            self.counted.insert(task.id.clone());
            has_changed = true;
        }
        has_changed
    }

    /// The one that makes `call`.
    fn is_at_work(&self, call: &Call) -> bool {
        let is_its = |task: &&Task| task.cli_id.as_deref() == call.subagent();
        let task = self.tasks.iter().find(is_its);
        task.is_none_or(|task| task.state == TaskState::Running)
    }

    /// The model ended some of them, or all. Their calls are told to have failed behind that.
    pub(crate) fn managed(&mut self, call: &Call, now: Timestamp) {
        if call.stage != Stage::Completed {
            return;
        }
        match call.arg("Action") {
            "kill_all" => {
                let tasks = self.tasks.iter_mut();
                for task in tasks.filter(|task| task.state == TaskState::Running) {
                    end(task, TaskState::Stopped, now);
                }
                self.out = 0;
            }
            "kill" => {
                let ids = list(&call.args, "ConversationIds").iter();
                for id in ids.filter_map(Value::as_str) {
                    self.is_ended(id, now);
                }
            }
            _ => {}
        }
    }

    /// The person refused `call`: `agy` ends the one that asked, and calls on nobody for it.
    pub(crate) fn is_refused(&mut self, call: &Call, now: Timestamp) {
        let Some(agent) = call.subagent() else {
            return;
        };
        self.is_ended(agent, now);
        let is_it = |task: &&Task| task.cli_id.as_deref() == Some(agent);
        if let Some(task) = self.tasks.iter().find(is_it) {
            // What it sent off may be at work yet.
            self.counted.insert(task.id.clone());
        }
    }

    fn is_ended(&mut self, agent: &str, now: Timestamp) {
        let place = self.place_of(agent);
        let task = place.map(|place| &mut self.tasks[place]);
        if let Some(task) = task.filter(|task| task.state == TaskState::Running) {
            end(task, TaskState::Stopped, now);
            // Of those that others sent off none was counted.
            let others = usize::from(self.is_any_running());
            self.out = self.out.saturating_sub(1).max(others);
        }
    }

    /// One waited for the person, however long that took, and is at work.
    pub(crate) fn goes_on(&mut self, now: Timestamp) {
        self.out = self.out.max(1);
        self.heard_at = Some(now);
    }

    pub(crate) fn is_any_running(&self) -> bool {
        let mut tasks = self.tasks.iter();
        tasks.any(|task| task.state == TaskState::Running)
    }

    /// How long one may be at work yet that nobody hears of; none where none is.
    pub(crate) fn may_work_for(&self, now: Timestamp) -> Option<u64> {
        let heard_at = self.heard_at.filter(|_| self.out > 0)?;
        AT_WORK_MS.checked_sub(millis_between(heard_at, now))
    }

    /// One that was taken to be done may be at work yet, and the model called on for it.
    pub(crate) fn may_come_back(&self, now: Timestamp) -> bool {
        let is_late = |at| millis_between(at, now) > AT_WORK_MS;
        !self.counted.is_empty() && !self.heard_at.is_none_or(is_late)
    }

    /// Nobody heard of them for so long that they are taken to be done. Whether any changed.
    pub(crate) fn are_forgotten(&mut self, now: Timestamp) -> bool {
        let running = self.tasks.iter();
        let running = running.filter(|task| task.state == TaskState::Running);
        let running: Vec<String> = running.map(|task| task.id.clone()).collect();
        let has_changed = self.settle_all(TaskState::Done, now);
        self.counted.extend(running);
        has_changed
    }

    /// Whether any changed: none of them runs any more.
    pub(crate) fn settle_all(&mut self, state: TaskState, now: Timestamp) -> bool {
        self.open.clear();
        self.counted.clear();
        self.out = 0;
        let mut has_changed = false;
        for task in &mut self.tasks {
            if task.state == TaskState::Running {
                end(task, state, now);
                task.is_end_untold = true;
                has_changed = true;
            }
        }
        has_changed
    }

    pub(crate) fn bytes(&self) -> usize {
        let tasks: usize = self.tasks.iter().map(Task::bytes).sum();
        let names = self.names.values().flatten().map(String::len);
        tasks + names.sum::<usize>() + self.open.iter().map(Call::bytes).sum::<usize>()
    }
}

fn end(task: &mut Task, state: TaskState, now: Timestamp) {
    task.state = state;
    task.ended_at = Some(now);
    let steps = task.steps.iter_mut();
    for step in steps.filter(|step| step.state == ToolState::Running) {
        step.state = ToolState::Stopped;
        step.ended_at = Some(now);
    }
}
