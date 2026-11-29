//! Stopping one background task from the desktop's panel: the plugin runs the CLI's own
//! `TaskStop` for it (`tasks/taskStop.ts`). A stop that worked has the task settled as stopped by
//! the CLI's answer itself; one the CLI turned down says why.

use cm_chat_proto::ChatCommandResult;
use cm_chat_proto::limits::cut_chars;

use super::desktop_command::{DesktopSwitch, SwitchResult};
use super::effects::{CommandOutcome, CommandRefused};
use super::tasks::TaskState;
use super::timers::Purpose;
use super::{Conversation, Request};
use crate::wire::BridgeCommand;

const ANSWER_WAIT_MS: u64 = 10_000;
const MAX_REASON_CHARS: usize = 300;

#[derive(Debug, Clone)]
pub(super) struct TaskStopping {
    pub(super) key: String,
    /// The task's id in the panel.
    task: String,
    request_id: String,
    number: u32,
}

impl Conversation {
    /// One stop per task at a time: asking again while one runs waits for the same answer.
    pub(super) fn stop_task(&mut self, key: &str, task: &str) -> CommandOutcome {
        if self.switches.stops.iter().any(|stop| stop.task == task) {
            return Ok(ChatCommandResult::Done);
        }
        let cli_id = self
            .tasks
            .find(|known| known.id == task)
            .filter(|known| known.state == TaskState::Running && known.is_background)
            .and_then(|known| known.cli_id.clone())
            .ok_or(CommandRefused::NoTask)?;
        let request_id = self.next_request_id("x");
        let number = self.switches.next_stop;
        self.switches.next_stop = number.wrapping_add(1);
        self.switches.stops.push(TaskStopping {
            key: key.to_owned(),
            task: task.to_owned(),
            request_id: request_id.clone(),
            number,
        });
        self.desktop_revision += 1;
        self.request(Request::Bridge(BridgeCommand::StopTask {
            request_id,
            task: cli_id,
        }));
        self.start_timer(Purpose::TaskStop(number), ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn task_stop_answered(&mut self, request_id: &str, ok: bool, text: &str) {
        let Some(index) = self
            .switches
            .stops
            .iter()
            .position(|stop| stop.request_id == request_id)
        else {
            return;
        };
        let reason = cut_chars(text.trim(), MAX_REASON_CHARS);
        let result = if ok {
            SwitchResult::Done
        } else {
            SwitchResult::Failed {
                reason: (!reason.is_empty()).then(|| reason.to_owned()),
            }
        };
        self.end_stop(index, result);
    }

    pub(super) fn task_stop_timed_out(&mut self, number: u32) {
        if let Some(index) = self
            .switches
            .stops
            .iter()
            .position(|stop| stop.number == number)
        {
            self.end_stop(index, SwitchResult::Unconfirmed);
        }
    }

    fn end_stop(&mut self, index: usize, result: SwitchResult) {
        let stop = self.switches.stops.remove(index);
        self.timers.cancel(Purpose::TaskStop(stop.number));
        self.note_outcome(stop.key, DesktopSwitch::StopTask, result);
    }

    /// The panel's tasks a stop is on its way for.
    pub fn stopping_tasks(&self) -> Vec<&str> {
        let own = self.switches.stops.iter().map(|stop| stop.task.as_str());
        match &self.successor {
            Some(successor) => successor.stopping_tasks(),
            None => own.collect(),
        }
    }
}
