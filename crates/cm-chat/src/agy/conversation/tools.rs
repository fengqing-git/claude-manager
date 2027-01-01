//! What the tools do: a row for every call of the conversation's own, and the commands and timers
//! that go on while the model does something else or nothing, for the desktop's panel.

use std::collections::VecDeque;

use cm_chat_proto::limits::one_line;
use cm_chat_proto::{ItemBody, ToolCall, ToolState, TurnEndReason};
use serde_json::Value;

use super::AgyConversation;
use crate::agy::attempts::wakes;
use crate::agy::call::{Call, Stage};
use crate::agy::rows::{Left, has_own_file, is_quiet, item_of, known, row_of};
use crate::agy::sessions;
use crate::agy::steps::list_of;
use crate::agy::subagents::{MANAGES, SENDS_OFF};
use crate::agy::wire::text;
use crate::conversation::items::Entry;
use crate::conversation::tasks::{Task, TaskKind, TaskState, new_task};

const COMMAND: &str = "run_command";
const TIMER: &str = "schedule";
/// Calls that are over and known by their names alone.
const MAX_LET_GO: usize = 500;
/// Commands that are over, as the panel still lists them.
const MAX_COMMANDS: usize = 100;

#[derive(Debug)]
struct Drawn {
    call: Call,
    row: String,
    left: Left,
    /// Its turn is over: what comes of it within the next one is still its own.
    is_left: bool,
    /// It has a row, though memory may have let go of that.
    is_shown: bool,
}

impl Drawn {
    /// The model does not have to wait for it, and hears when it is over.
    fn may_go_on(&self) -> bool {
        let is_one = [COMMAND, TIMER].contains(&self.call.name.as_str());
        is_one && self.call.stage == Stage::Open && !self.call.is_denied
    }
}

#[derive(Debug, Default)]
pub(super) struct Tools {
    /// Those of the turn that runs, and those that are not over.
    calls: Vec<Drawn>,
    /// The ones after that, by their ids, the oldest first.
    let_go: VecDeque<String>,
    /// The commands and timers the model went on without, by their rows.
    commands: Vec<Task>,
    /// One of them ended while the model did nothing: it hears of that, and may say something.
    has_ended: bool,
}

impl Tools {
    fn place_of(&self, id: &str) -> Option<usize> {
        self.calls.iter().rposition(|drawn| drawn.call.id == id)
    }

    /// Something of the conversation's own is being done that the model waits for.
    pub(super) fn is_at_work(&self) -> bool {
        let mut calls = self.calls.iter();
        calls.any(|drawn| {
            !drawn.call.is_over() && !drawn.call.is_denied && drawn.left == Left::Running
        })
    }

    /// The model does nothing before the call at `at` is over.
    fn is_waited_for(&self, at: usize) -> bool {
        let drawn = &self.calls[at];
        drawn.left == Left::Running && !drawn.call.is_over()
    }

    /// A command or a timer is not over yet, whether the model goes on without it or not.
    pub(super) fn has_command(&self) -> bool {
        self.goes_on() || self.calls.iter().any(Drawn::may_go_on)
    }

    /// Something goes on without the model.
    pub(super) fn goes_on(&self) -> bool {
        self.running_count() > 0
    }

    /// What goes on, or did until just now, may have the model called on again.
    pub(super) fn may_wake(&self) -> bool {
        self.has_ended || self.goes_on()
    }

    /// The model was called on: whether for the end of a command or a timer.
    pub(super) fn take_wake(&mut self) -> bool {
        std::mem::take(&mut self.has_ended)
    }

    pub(super) fn commands(&self) -> &[Task] {
        &self.commands
    }

    pub(super) fn running_count(&self) -> usize {
        let running = self.commands.iter();
        running
            .filter(|task| task.state == TaskState::Running)
            .count()
    }

    pub(super) fn bytes(&self) -> usize {
        let calls = self.calls.iter().map(|drawn| drawn.call.bytes());
        calls.chain(self.commands.iter().map(Task::bytes)).sum()
    }
}

/// What the panel says of a command or a timer that goes on.
fn task_of(call: &Call, row: &str, servers: &[String]) -> Task {
    let started_at = Some(call.started_at);
    if call.name == TIMER {
        return Task {
            title: one_line(call.arg("Prompt")),
            detail: call.arg("CronExpression").to_owned(),
            ..new_task(row, TaskKind::Other, started_at)
        };
    }
    let input = known(call, servers).input;
    let word = |key: &str| text(&input, key).unwrap_or_default().to_owned();
    Task {
        title: word("description"),
        command: word("command"),
        ..new_task(row, TaskKind::Shell, started_at)
    }
}

impl AgyConversation {
    /// `begins` tells a new call; the others are news of one.
    pub(super) fn on_call(&mut self, told: &Value, begins: bool) {
        let Some(id) = text(told, "toolCallId").filter(|id| !id.is_empty()) else {
            return;
        };
        let is_subagents = id.contains(':');
        let known = self.tools.place_of(id);
        let was_known = self.items.contains(id) || self.tools.let_go.iter().any(|one| one == id);
        let is_new = known.is_none() && (begins || !was_known);
        if is_new && !is_subagents {
            self.held_is_the_end();
            self.held_is_over();
        }
        let running = self.turn.running();
        if running.is_some_and(|running| running.is_given_up) && known.is_none() {
            return;
        }
        // Said once more, or a subagent's, it is no word on what the model does.
        let is_waited_for = known.is_some_and(|at| self.tools.is_waited_for(at));
        if is_waited_for || (is_new && !is_subagents) {
            self.sure_of_words();
        }
        if Call::new(told, self.now).is_some_and(|call| call.is_over()) {
            self.withdraw_card_of(id);
        }
        if is_subagents {
            if let Some(running) = self.turn.running_mut().filter(|_| is_new) {
                running.attempts.helper_worked();
            }
            let in_turn = self.turn.is_running();
            let names = &self.setup.names;
            self.subagents.on_call(told, self.now, names, in_turn);
            self.desktop.revision += 1;
            return;
        }
        let is_news = match known {
            Some(at) => !self.tools.calls[at].call.is_over(),
            None => is_new,
        };
        if is_news {
            // Of a call that was over, the plan is an earlier turn's.
            self.note_plan(told);
        }
        if let Some(at) = known {
            let running = self.turn.running();
            // The model's request failed: it waits for no command.
            let has_failed = self.turn.holds_error();
            let does_nothing = self.is_unread_yet()
                || has_failed
                || running.is_none_or(|running| running.has_answered());
            let drawn = &mut self.tools.calls[at];
            let was_over = drawn.call.is_over();
            drawn.call.take(told, self.now);
            let is_alone = drawn.left == Left::Behind || has_failed;
            let ends = is_alone && !was_over && drawn.call.is_over();
            if self.stopping.is_some() {
                if ends || drawn.left == Left::Running {
                    drawn.left = Left::Stopped;
                }
            } else {
                self.tools.has_ended |= ends && does_nothing;
            }
            self.draw_call(at);
            return;
        }
        if !begins && was_known {
            return;
        }
        let Some(call) = Call::new(told, self.now) else {
            return;
        };
        if self.does_something() {
            // The count that came ahead of it is of the answer that makes the call.
            self.sure_of_words();
            self.note_wake();
        } else if self
            .turn
            .running()
            .is_some_and(|running| running.is_unwoken)
        {
            self.note_wake();
        }
        self.turn.last_told = Some(call.id.clone());
        self.stream_is_over();
        self.step_begins(None);
        if wakes(&call.name)
            && let Some(running) = self.turn.running_mut()
        {
            running.attempts.has_helpers();
        }
        let row = self.free_id(&call.id);
        self.tools.calls.push(Drawn {
            call,
            row,
            left: Left::Running,
            is_left: false,
            is_shown: false,
        });
        self.draw_call(self.tools.calls.len() - 1);
    }

    /// The person turned down the call `id`.
    pub(super) fn call_denied(&mut self, id: &str) {
        if let Some(at) = self.tools.place_of(id) {
            self.tools.calls[at].call.is_denied = true;
            self.draw_call(at);
        }
    }

    fn draw_call(&mut self, at: usize) {
        if self.tools.calls[at].call.is_spent() {
            return;
        }
        self.show_call(at);
        let drawn = &mut self.tools.calls[at];
        drawn.is_shown = true;
        if drawn.call.is_over() {
            drawn.call.spend();
        }
    }

    fn show_call(&mut self, at: usize) {
        let drawn = &self.tools.calls[at];
        let (row, call) = (drawn.row.clone(), &drawn.call);
        if call.name == SENDS_OFF {
            self.subagents.sent_off(call, &row, &self.setup.names);
            self.desktop.revision += 1;
        }
        if call.name == MANAGES {
            self.subagents.managed(call, self.now);
            self.desktop.revision += 1;
        }
        if let Some(plan) = list_of(call) {
            self.desktop.plan = plan;
            self.desktop.revision += 1;
        }
        if is_quiet(call) {
            return;
        }
        if sessions::is_start(call, &self.setup.names) {
            let body = sessions::card(call, &self.setup.names, drawn.left, self.now);
            self.show_row(at, body, None);
            return;
        }
        let (shown, full) = row_of(call, &row, &self.setup.names, drawn.left);
        let is_over = call.is_over();
        let is_own = has_own_file(call);
        if !is_own {
            self.turn.note_file(&row, &shown);
        }
        if is_over {
            self.end_command(&row, &shown);
        }
        self.show_row(at, ItemBody::Tool(Box::new(shown)), full);
    }

    /// Draws the row of the call at `at`, or changes it.
    fn show_row(&mut self, at: usize, body: ItemBody, full: Option<String>) {
        let drawn = &self.tools.calls[at];
        let (row, is_shown) = (drawn.row.clone(), drawn.is_shown);
        if self.items.contains(&row) {
            self.change_item(&row, |entry| {
                if !sessions::says_less(&body, &entry.item.body) {
                    entry.item.body = body;
                    entry.full = full;
                }
            });
            return;
        }
        let began_at = if is_shown {
            drawn.call.started_at
        } else {
            self.now
        };
        let mut entry = Entry::new(item_of(&row, began_at, body));
        entry.full = full;
        if is_shown {
            // Memory let go of it: only the past has it yet.
            self.changed_past.push(entry);
            return;
        }
        self.add_entry(entry, false);
        for item in self.items.trim_details() {
            self.emit(cm_chat_proto::ChatEventBody::ItemChanged { item });
        }
    }

    /// The model answered while its commands run: it does not wait for them.
    pub(super) fn tools_go_on_alone(&mut self) {
        let mut has_any = false;
        for drawn in &mut self.tools.calls {
            if drawn.left != Left::Running || !drawn.may_go_on() {
                continue;
            }
            drawn.left = Left::Behind;
            has_any = true;
            let task = task_of(&drawn.call, &drawn.row, &self.setup.names);
            self.tools.commands.push(task);
        }
        if !has_any {
            return;
        }
        let mut over = self.tools.commands.len().saturating_sub(MAX_COMMANDS);
        self.tools.commands.retain(|task| {
            let is_kept = over == 0 || task.state == TaskState::Running;
            over -= usize::from(!is_kept);
            is_kept
        });
        self.desktop.revision += 1;
        if let Some(running) = self.turn.running_mut() {
            running.attempts.may_be_woken();
        }
        for at in 0..self.tools.calls.len() {
            if self.tools.calls[at].left == Left::Behind {
                self.draw_call(at);
            }
        }
    }

    fn end_command(&mut self, row: &str, shown: &ToolCall) {
        let now = self.now;
        let mut commands = self.tools.commands.iter_mut();
        let Some(task) = commands.find(|task| task.id == row) else {
            return;
        };
        if task.state != TaskState::Running {
            return;
        }
        task.state = match shown.state {
            ToolState::Error => TaskState::Failed,
            ToolState::Stopped => TaskState::Stopped,
            _ => TaskState::Done,
        };
        task.ended_at = Some(now);
        task.set_result(shown.output.as_deref().unwrap_or_default());
        self.desktop.revision += 1;
    }

    /// The turn is over, for `reason`: a command goes on without it, and nothing else does, but
    /// for subagents where `goes_on`. The model was told of each that ended, unless `is_unsaid`.
    pub(super) fn settle_tools(&mut self, reason: TurnEndReason, goes_on: bool, is_unsaid: bool) {
        self.tools.has_ended &= is_unsaid;
        for at in 0..self.tools.calls.len() {
            let drawn = &mut self.tools.calls[at];
            if drawn.call.is_over() || drawn.left != Left::Running {
                continue;
            }
            drawn.left = if reason == TurnEndReason::Done {
                Left::Behind
            } else {
                Left::Stopped
            };
            self.draw_call(at);
        }
        let Tools { calls, let_go, .. } = &mut self.tools;
        calls.retain_mut(|drawn| {
            let was_left = std::mem::replace(&mut drawn.is_left, true);
            let is_kept = !drawn.call.is_over() && (drawn.left == Left::Behind || !was_left);
            if !is_kept {
                let_go.push_back(drawn.call.id.clone());
            }
            is_kept
        });
        let_go.drain(..let_go.len().saturating_sub(MAX_LET_GO));
        if goes_on && (self.has_subagents() || self.subagents.may_come_back(self.now)) {
            return;
        }
        let state = match reason {
            TurnEndReason::Stopped => TaskState::Stopped,
            _ => TaskState::Done,
        };
        self.subagents_are(state);
    }

    /// None of them runs any more, as far as anybody knows.
    pub(super) fn subagents_are(&mut self, state: TaskState) {
        if self.subagents.settle_all(state, self.now) {
            self.desktop.revision += 1;
        }
    }

    /// The program is gone, and all that ran in it.
    pub(super) fn tools_are_gone(&mut self) {
        for at in 0..self.tools.calls.len() {
            self.tools.calls[at].left = Left::Stopped;
            self.draw_call(at);
        }
        self.tools.calls.clear();
        self.tools.has_ended = false;
        let now = self.now;
        for task in &mut self.tools.commands {
            if task.state == TaskState::Running {
                task.state = TaskState::Stopped;
                task.ended_at = Some(now);
                self.desktop.revision += 1;
            }
        }
        if self.subagents.settle_all(TaskState::Stopped, now) {
            self.desktop.revision += 1;
        }
    }
}
