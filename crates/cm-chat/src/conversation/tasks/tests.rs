//! `tasks/taskModel.test.ts` of the desktop, against the list's functions.

use cm_chat_proto::Timestamp;
use cm_chat_proto::ToolState;
use serde_json::{Value, json};

use super::{CallSeen, Step, Task, TaskKind, TaskState, Tasks, task_kind_of};
use crate::wire::{InFlightTask, LaunchedTask};

fn at(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).expect("a time")
}

fn call(tool: &str, input: Value, ms: i64) -> CallSeen {
    CallSeen {
        tool: tool.to_owned(),
        input,
        started_at: at(ms),
    }
}

fn shell(id: &str, cli_id: Option<&str>) -> Tasks {
    let mut tasks = Tasks::default();
    let input =
        json!({ "command": "make\nmore", "description": "Build", "run_in_background": true });
    tasks.start_call(id, TaskKind::Shell, &call("Bash", input, 1000), None);
    if let Some(cli_id) = cli_id {
        tasks.list[0].cli_id = Some(cli_id.to_owned());
    }
    tasks
}

fn agent(tool: &str, input: Value, agent: &str, is_background: bool) -> Tasks {
    let mut tasks = Tasks::default();
    tasks.start_call(tool, TaskKind::Agent, &call("Agent", input, 0), None);
    tasks.start_agent(
        (Some(tool), agent, None),
        "Look",
        "Explore",
        is_background,
        at(0),
    );
    tasks
}

fn first(tasks: &Tasks) -> &Task {
    &tasks.list()[0]
}

fn launched(id: &str) -> LaunchedTask {
    LaunchedTask {
        id: id.to_owned(),
        name: String::new(),
    }
}

#[test]
fn knows_calls_that_start_something_on_the_side_and_leaves_plain_calls_alone() {
    let background = json!({ "run_in_background": true });
    assert_eq!(task_kind_of("Agent", &json!({})), Some(TaskKind::Agent));
    assert_eq!(task_kind_of("Task", &json!({})), Some(TaskKind::Agent));
    assert_eq!(task_kind_of("Monitor", &json!({})), Some(TaskKind::Monitor));
    assert_eq!(
        task_kind_of("Workflow", &json!({})),
        Some(TaskKind::Workflow)
    );
    assert_eq!(task_kind_of("Bash", &background), Some(TaskKind::Shell));
    assert_eq!(task_kind_of("Bash", &json!({ "command": "ls" })), None);
    assert_eq!(
        task_kind_of("Bash", &json!({ "run_in_background": "true" })),
        None
    );
    assert_eq!(task_kind_of("Read", &json!({})), None);
}

#[test]
fn names_a_command_by_its_description_or_else_its_first_line() {
    assert_eq!(first(&shell("call", None)).title, "Build");
    let mut bare = Tasks::default();
    bare.start_call(
        "x",
        TaskKind::Shell,
        &call("Bash", json!({ "command": "make\nmore" }), 0),
        None,
    );
    assert_eq!(
        (first(&bare).title.as_str(), first(&bare).command.as_str()),
        ("make", "make\nmore")
    );
}

#[test]
fn does_not_count_the_same_call_twice() {
    let mut tasks = shell("call", Some("shell-1"));
    tasks.start_call(
        "call",
        TaskKind::Shell,
        &call("Bash", json!({}), 2000),
        None,
    );
    assert_eq!(tasks.list().len(), 1);
}

#[test]
fn takes_a_launch_as_a_start_not_an_end() {
    let mut tasks = shell("call", None);
    tasks.end_call(
        "call",
        None,
        (false, "running"),
        Some(&launched("shell-1")),
        at(2000),
    );
    let task = first(&tasks);
    assert_eq!(
        (
            task.state,
            task.cli_id.as_deref(),
            task.result.as_str(),
            task.ended_at
        ),
        (TaskState::Running, Some("shell-1"), "", None)
    );
}

#[test]
fn ends_a_command_that_never_went_to_the_background_with_what_it_printed() {
    let mut tasks = shell("call", None);
    tasks.end_call("call", None, (false, "done quickly"), None, at(2000));
    let task = first(&tasks);
    assert_eq!(
        (task.state, task.result.as_str(), task.ended_at),
        (TaskState::Done, "done quickly", Some(at(2000)))
    );
}

#[test]
fn marks_a_call_refused_outright_as_failed_even_a_background_subagent() {
    let mut tasks = agent("a", json!({ "run_in_background": true }), "x", true);
    tasks.end_call("a", None, (true, "no"), None, at(5));
    assert_eq!(
        (first(&tasks).state, first(&tasks).result.as_str()),
        (TaskState::Failed, "no")
    );
}

#[test]
fn leaves_a_background_subagent_running_when_its_call_returns() {
    let mut tasks = agent("a", json!({}), "x", true);
    tasks.end_call("a", None, (false, "ok"), None, at(5));
    let task = first(&tasks);
    assert_eq!(
        (task.state, task.title.as_str(), task.detail.as_str()),
        (TaskState::Running, "Look", "Explore")
    );
}

#[test]
fn gives_each_of_a_workflows_agents_a_row_though_all_name_the_workflows_call() {
    let mut tasks = Tasks::default();
    tasks.start_call(
        "w",
        TaskKind::Workflow,
        &call("Workflow", json!({ "description": "Review" }), 0),
        None,
    );
    for name in ["one", "two"] {
        tasks.start_agent(
            (Some("w"), name, None),
            name,
            "general-purpose",
            true,
            at(0),
        );
    }
    let ids: Vec<&str> = tasks.list().iter().map(|task| task.id.as_str()).collect();
    assert_eq!(ids, ["w", "agent-one", "agent-two"]);
    assert_eq!(first(&tasks).cli_id, None);
}

#[test]
fn takes_a_resumed_agent_up_again_in_its_old_row() {
    let mut tasks = Tasks::default();
    tasks.start_agent((None, "x", None), "Look", "", true, at(0));
    tasks.end_agent("x", "answer", "Done", at(5));
    tasks.start_agent((Some("s"), "x", None), "", "", true, at(9));
    assert_eq!(tasks.list().len(), 1);
    let task = first(&tasks);
    assert_eq!(
        (task.state, task.ended_at, task.title.as_str()),
        (TaskState::Running, None, "Look")
    );
}

#[test]
fn reads_how_a_subagents_turn_ended() {
    for (reason, state) in [
        ("answer", TaskState::Done),
        ("aborted", TaskState::Stopped),
        ("error", TaskState::Failed),
        ("refusal", TaskState::Failed),
    ] {
        let mut tasks = Tasks::default();
        tasks.start_agent((None, "x", None), "", "", true, at(0));
        tasks.end_agent("x", reason, "", at(1));
        assert_eq!(first(&tasks).state, state, "{reason}");
    }
}

#[test]
fn keeps_what_a_subagent_runs_on_through_its_end_and_takes_nothing_for_a_stranger() {
    let mut tasks = agent("a", json!({}), "x", true);
    tasks.set_agent_run("nobody", "claude-opus-5-5", Some("max"));
    assert_eq!(first(&tasks).model, None);
    tasks.set_agent_run("x", "claude-sonnet-5-5", Some("medium"));
    tasks.set_agent_run("x", "claude-opus-5-5", Some("max"));
    tasks.end_agent("x", "answer", "Done", at(5));
    let task = first(&tasks);
    assert_eq!(
        (task.state, task.model.as_deref(), task.effort.as_deref()),
        (TaskState::Done, Some("claude-opus-5-5"), Some("max"))
    );
}

fn handback(message: Value) -> Step {
    let mut step = Step::new(
        "h",
        "SubagentHandback",
        json!({ "message": message }),
        at(0),
    );
    step.state = ToolState::Done;
    step
}

const POINTER: &str =
    "This agent’s report was delivered to you as a message from \"x\". Read it there.";

#[test]
fn falls_back_on_a_subagents_own_answer_and_shows_nothing_rather_than_the_pointer() {
    let cut = || {
        let mut tasks = agent("a", json!({}), "x", false);
        tasks.add_step("x", handback(Value::Null));
        tasks
    };
    let mut answered = cut();
    answered.end_agent("x", "answer", "From the answer", at(5));
    answered.end_call("a", None, (false, POINTER), None, at(6));
    assert_eq!(first(&answered).result, "From the answer");
    let mut silent = cut();
    silent.end_agent("x", "answer", "", at(5));
    let mut notified = cut();
    notified.end_agent("x", "answer", "", at(5));
    silent.end_call("a", None, (false, POINTER), None, at(6));
    assert_eq!(first(&silent).result, "");
    notified.end_task((Some("x"), Some("a")), "completed", "", POINTER, at(6));
    assert_eq!(first(&notified).result, "");
}

#[test]
fn keeps_taking_the_notifications_result_for_a_subagent_that_answered_plainly() {
    let mut tasks = agent("a", json!({ "run_in_background": true }), "x", true);
    tasks.end_task((Some("x"), Some("a")), "completed", "", "Plain", at(6));
    assert_eq!(first(&tasks).result, "Plain");
}

#[test]
fn finds_a_task_by_the_call_that_started_it_when_the_id_is_unknown() {
    let mut tasks = shell("call", None);
    tasks.end_task((Some("other"), Some("call")), "completed", "", "", at(5));
    assert_eq!(first(&tasks).state, TaskState::Done);
}

#[test]
fn keeps_what_a_task_left_when_its_last_word_brings_nothing_new() {
    let mut tasks = shell("call", Some("shell-1"));
    tasks.set_output("shell-1", "kept");
    tasks.end_task((Some("shell-1"), None), "completed", "", "", at(5));
    assert_eq!(first(&tasks).result, "kept");
}

#[test]
fn has_the_last_say_over_a_guess_from_the_in_flight_list() {
    let mut tasks = shell("call", Some("shell-1"));
    tasks.match_in_flight(&[], at(3));
    assert_eq!(first(&tasks).state, TaskState::Done);
    tasks.end_task((Some("shell-1"), None), "failed", "bad", "", at(9));
    let task = first(&tasks);
    assert_eq!(
        (task.state, task.summary.as_str(), task.ended_at),
        (TaskState::Failed, "bad", Some(at(3)))
    );
}

#[test]
fn leaves_alone_what_the_in_flight_list_is_not_about_a_subagent_the_turn_waits_for() {
    let mut tasks = agent("a", json!({}), "x", false);
    tasks.match_in_flight(&[], at(5));
    assert_eq!(first(&tasks).state, TaskState::Running);
}

#[test]
fn adds_what_no_call_announced_from_the_in_flight_list() {
    let mut tasks = shell("call", Some("shell-1"));
    let item = |id: &str| InFlightTask {
        id: id.to_owned(),
        task_type: "shell".to_owned(),
        description: "Tail".to_owned(),
        command: String::new(),
        detail: String::new(),
    };
    tasks.match_in_flight(&[item("shell-1"), item("new")], at(5));
    let listed: Vec<_> = tasks
        .list()
        .iter()
        .map(|task| {
            (
                task.id.as_str(),
                task.state,
                task.is_background,
                task.title.as_str(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("call", TaskState::Running, true, "Build"),
            ("new", TaskState::Running, true, "Tail")
        ]
    );
}

#[test]
fn stops_only_what_the_turn_was_waiting_for() {
    let mut tasks = Tasks::default();
    tasks.start_call("a", TaskKind::Agent, &call("Agent", json!({}), 0), None);
    let input = json!({ "command": "make", "run_in_background": true });
    tasks.start_call("s", TaskKind::Shell, &call("Bash", input, 0), None);
    tasks.settle_foreground(TaskState::Stopped, at(5));
    let states: Vec<TaskState> = tasks.list().iter().map(|task| task.state).collect();
    assert_eq!(states, [TaskState::Stopped, TaskState::Running]);
}

#[test]
fn never_drops_a_running_task_to_make_room() {
    let mut tasks = shell("live", None);
    for index in 0..400 {
        let id = format!("old-{index}");
        tasks.start_call(&id, TaskKind::Shell, &call("Bash", json!({}), 0), None);
        tasks.end_call(&id, None, (false, ""), None, at(1));
    }
    tasks.start_call("new", TaskKind::Shell, &call("Bash", json!({}), 0), None);
    assert_eq!(tasks.list().len(), 400);
    assert!(tasks.list().iter().any(|task| task.id == "live"));
    assert!(!tasks.list().iter().any(|task| task.id == "old-0"));
}

#[test]
fn replaces_a_running_commands_output_with_the_latest() {
    let mut tasks = shell("call", Some("shell-1"));
    tasks.set_output("shell-1", "a");
    tasks.set_output("shell-1", "a\nb");
    assert_eq!(first(&tasks).result, "a\nb");
}

#[test]
fn tells_a_subagents_worktree_by_its_id_or_by_the_call_that_started_it() {
    let mut tasks = Tasks::default();
    for (id, cli) in [("call-1", "a1"), ("call-2", "a2")] {
        tasks.start_call(
            id,
            TaskKind::Agent,
            &call("Agent", json!({ "description": "Look" }), 0),
            None,
        );
        tasks.list.last_mut().expect("a task").cli_id = Some(cli.to_owned());
    }
    tasks.set_branch(Some("a1"), None, "worktree-x");
    tasks.set_branch(None, Some("call-2"), "cm/work/3");
    tasks.set_branch(Some("nobody"), None, "y");
    let branches: Vec<Option<&str>> = tasks
        .list()
        .iter()
        .map(|task| task.branch.as_deref())
        .collect();
    assert_eq!(branches, [Some("worktree-x"), Some("cm/work/3")]);
}
