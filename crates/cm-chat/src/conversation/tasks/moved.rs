//! Commands on the person's computer that the CLI moved to the background. Of the end of one it
//! says the task's id alone, and calls it completed however it left; what it ran, and so what its
//! exit code means, is known from the call that brought the id.

use cm_chat_proto::limits::{MAX_TOOL_STRING_BYTES, one_line};
use cm_chat_proto::{TaskEnd, Timestamp};
use serde_json::Value;

use super::list::Tasks;
use super::{CallSeen, Task, TaskKind, TaskState};
use crate::translate::{
    HOST_JOB_START, HOST_RUN, ended_server_tool, how_it_left, left_with_one, moved_to_task,
    tool_target,
};

/// As many as are remembered: the oldest goes first.
const MAX_MOVED: usize = 64;

#[derive(Debug, Clone)]
pub(super) struct Moved {
    /// The CLI's id for the task it goes on as.
    task: String,
    call: String,
    title: String,
    /// What the exit code 1 says of it.
    with_one: TaskEnd,
    started_at: Timestamp,
}

impl Moved {
    fn new(task: &str, id: &str, call: &CallSeen) -> Self {
        // One cut to the contract's bound has lost its end, and with it what a 1 means.
        let command = call.input.get("command").and_then(Value::as_str);
        let whole = command.filter(|command| command.len() + 4 <= MAX_TOOL_STRING_BYTES);
        let target = tool_target(&call.input);
        Self {
            task: task.to_owned(),
            call: id.to_owned(),
            title: target.map_or_else(String::new, |target| one_line(&target.short)),
            with_one: whole.map_or(TaskEnd::Failed, left_with_one),
            started_at: call.started_at,
        }
    }

    /// Names its task by what it runs: the CLI knows only which tool of which server that is.
    pub(super) fn name(&self, task: &mut Task) {
        task.started_at = Some(self.started_at);
        if !self.title.is_empty() {
            task.title.clone_from(&self.title);
        }
    }

    /// The same once it is over, as the command it was.
    pub(super) fn name_ended(&self, task: &mut Task) {
        self.name(task);
        task.kind = TaskKind::Shell;
        task.detail.clear();
    }
}

impl Tasks {
    /// Remembers a command on the computer whose call came back with the CLI's word that it
    /// waits for it no longer.
    pub(super) fn note_moved(&mut self, id: &str, call: &CallSeen, said: &str) {
        let is_command = matches!(
            call.tool.as_str(),
            "mcp__host__run" | "mcp__host__job_start"
        );
        let Some(task) = moved_to_task(said).filter(|_| is_command) else {
            return;
        };
        if self.moved.len() >= MAX_MOVED {
            self.moved.remove(0);
        }
        self.moved.push(Moved::new(task, id, call));
    }

    pub(super) fn moved_as(&self, task: Option<&str>) -> Option<&Moved> {
        let task = task?;
        self.moved.iter().rfind(|moved| moved.task == task)
    }

    /// The call of the command that goes on as `task`.
    pub(crate) fn call_moved_as(&self, task: Option<&str>) -> Option<&str> {
        self.moved_as(task).map(|moved| moved.call.as_str())
    }
}

/// How a task ended that the CLI calls completed, and whether nothing says so.
pub(super) fn completed(summary: &str, answer: &str, moved: Option<&Moved>) -> (TaskState, bool) {
    if ended_server_tool(summary) != Some(HOST_RUN) {
        return (TaskState::Done, false);
    }
    let with_one = moved.map_or(TaskEnd::Failed, |moved| moved.with_one);
    match how_it_left(answer, with_one) {
        TaskEnd::Failed => (TaskState::Failed, false),
        end => (TaskState::Done, end == TaskEnd::Unknown),
    }
}

/// Whether all the CLI calls completed is a command's start: the command itself goes on.
pub(super) fn is_only_begun(state: TaskState, summary: &str) -> bool {
    state == TaskState::Done && ended_server_tool(summary) == Some(HOST_JOB_START)
}
