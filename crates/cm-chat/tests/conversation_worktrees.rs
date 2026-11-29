//! Worktrees in a conversation: Claude's own moves into and out of them, and the branches its
//! subagents work on (`chatModel.test.ts` of the desktop, worktrees).

mod support;

use cm_chat::conversation::{Fact, SessionWorktree, Task, TaskState};
use cm_chat_proto::{ItemBody, ToolState, WorktreeChange};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, assert_matches, event, tool_end, tool_start, turn_start};

const PATH: &str = "/repo/.claude/worktrees/fix-login";

fn agent_start(tool: &str, agent: &str, description: &str, is_background: bool) -> Value {
    event(
        json!({ "kind": "agent_start", "tool": tool, "agent": agent, "description": description,
        "type": "Explore", "isBackground": is_background }),
    )
}

fn step_start(id: &str, tool: &str, input: Value, agent: &str) -> Value {
    event(json!({ "kind": "tool_start", "id": id, "tool": tool, "input": input, "agent": agent }))
}

fn tasks(harness: &Harness) -> Vec<Task> {
    harness.conversation.tasks().to_vec()
}

fn fix_login() -> SessionWorktree {
    SessionWorktree {
        path: PATH.to_owned(),
        name: "fix-login".to_owned(),
        branch: Some("worktree-fix-login".to_owned()),
    }
}

fn enter(harness: &mut Harness, worktree: Value) {
    harness.lines(vec![
        tool_start("before", "Bash", json!({})),
        tool_start("enter", "EnterWorktree", json!({ "name": "asked-for" })),
        tool_end("before", json!({})),
        tool_end(
            "enter",
            json!({ "text": "Created worktree", "worktree": worktree }),
        ),
    ]);
}

#[test]
fn replaces_claudes_own_call_to_enter_a_worktree_with_a_row_that_keeps_its_id() {
    let mut harness = Harness::started();
    enter(
        &mut harness,
        json!({ "path": PATH, "branch": "worktree-fix-login" }),
    );
    let items = harness.items();
    assert_matches(
        &items[0],
        json!({ "id": "before", "body": { "kind": "tool", "state": "done" } }),
    );
    assert_eq!(
        (items[1].id.as_str(), &items[1].body),
        (
            "enter",
            &ItemBody::Worktree {
                change: WorktreeChange::Entered,
                name: "fix-login".to_owned(),
                branch: Some("worktree-fix-login".to_owned()),
                base: None,
                default_branch: None,
            }
        )
    );
    let mut running = Harness::started();
    running.line(tool_start("enter", "EnterWorktree", json!({ "name": "x" })));
    assert_matches(
        &running.items()[0],
        json!({ "body": { "kind": "tool", "name": "EnterWorktree", "state": "running" } }),
    );
}

#[test]
fn names_the_worktree_by_what_the_call_asked_for_when_its_result_names_none() {
    for (input, name) in [
        (json!({ "name": "asked-for" }), "asked-for"),
        (json!({}), ""),
    ] {
        let mut harness = Harness::started();
        harness.lines(vec![
            tool_start("a", "EnterWorktree", input),
            tool_end("a", json!({})),
        ]);
        assert_matches(
            &harness.items()[0],
            json!({ "body": { "kind": "worktree", "change": "entered", "name": name } }),
        );
    }
}

#[test]
fn replaces_the_call_to_leave_with_a_row_that_names_the_worktree_the_session_was_in() {
    let mut inside = Harness::started();
    inside.fact(Fact::Worktree(Some(fix_login())));
    inside.lines(vec![
        tool_start("exit", "ExitWorktree", json!({ "action": "keep" })),
        tool_end("exit", json!({})),
    ]);
    assert_eq!(
        inside.items()[0].body,
        ItemBody::Worktree {
            change: WorktreeChange::Left,
            name: "fix-login".to_owned(),
            branch: Some("worktree-fix-login".to_owned()),
            base: None,
            default_branch: None,
        }
    );
    let mut outside = Harness::started();
    outside.lines(vec![
        tool_start("exit", "ExitWorktree", json!({ "action": "keep" })),
        tool_end("exit", json!({})),
    ]);
    assert_matches(
        &outside.items()[0],
        json!({ "body": { "kind": "worktree", "change": "left", "name": "" } }),
    );
}

#[test]
fn leaves_a_failed_call_the_failed_tool_row_it_is() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("enter", "EnterWorktree", json!({ "name": "x" })),
        tool_end("enter", json!({ "isError": true, "text": "not a git repository", "worktree": { "path": PATH, "branch": null } })),
    ]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "kind": "tool", "state": "error", "output": "not a git repository", "isBlocked": false } }),
    );
}

#[test]
fn leaves_a_subagents_own_move_among_the_subagents_steps() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("call", "Agent", json!({ "description": "Look" })),
        agent_start("call", "a1", "Look", false),
        step_start("enter", "EnterWorktree", json!({ "name": "x" }), "a1"),
        tool_end(
            "enter",
            json!({ "agent": "a1", "worktree": { "path": PATH, "branch": "worktree-fix-login" } }),
        ),
    ]);
    assert_eq!(harness.kinds(), ["tool"]);
    assert_eq!(tasks(&harness)[0].steps[0].state, ToolState::Done);
}

#[test]
fn marks_a_call_the_worktrees_isolation_refused_on_the_main_thread_and_in_a_subagent() {
    let refusal =
        "Edit was blocked: this session is isolated in the worktree /repo/.claude/worktrees/x";
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("edit", "Edit", json!({ "file_path": "/repo/a.ts" })),
        tool_end("edit", json!({ "isError": true, "text": refusal })),
        tool_start("other", "Bash", json!({ "command": "false" })),
        tool_end("other", json!({ "isError": true, "text": "exit 1" })),
        tool_start(
            "fine",
            "Bash",
            json!({ "command": "echo is isolated in the worktree" }),
        ),
        tool_end("fine", json!({ "text": "is isolated in the worktree" })),
    ]);
    let blocked: Vec<bool> = harness
        .items()
        .iter()
        .map(|item| matches!(&item.body, ItemBody::Tool(call) if call.is_blocked))
        .collect();
    assert_eq!(blocked, [true, false, false]);
    let mut nested = Harness::started();
    nested.lines(vec![
        tool_start("call", "Agent", json!({ "description": "Look" })),
        agent_start("call", "a1", "Look", false),
        step_start("n", "Bash", json!({}), "a1"),
        tool_end("n", json!({ "agent": "a1", "isError": true, "text": "The path resolved to the shared checkout" })),
    ]);
    let step = &tasks(&nested)[0].steps[0];
    assert_eq!((step.state, step.is_blocked), (ToolState::Error, true));
}

#[test]
fn labels_a_subagent_with_the_branch_of_the_worktree_it_works_in() {
    let running = || {
        let mut harness = Harness::started();
        harness.lines(vec![
            tool_start(
                "call",
                "Agent",
                json!({ "description": "Look", "isolation": "worktree" }),
            ),
            agent_start("call", "a1", "Look", false),
        ]);
        harness
    };
    let branch = |harness: &Harness| tasks(harness)[0].branch.clone();
    let mut harness = running();
    assert_eq!(branch(&harness), None);
    harness.line(event(
        json!({ "kind": "agent_worktree", "agent": "a1", "path": PATH, "branch": null }),
    ));
    assert_eq!(branch(&harness), None);
    harness.line(event(json!({ "kind": "agent_worktree", "agent": "a1", "path": PATH, "branch": "worktree-agent-a1" })));
    assert_eq!(branch(&harness).as_deref(), Some("worktree-agent-a1"));
    harness.line(tool_end(
        "call",
        json!({ "text": "done", "worktree": { "path": PATH, "branch": "worktree-fix-login" } }),
    ));
    assert_eq!(
        (tasks(&harness)[0].state, branch(&harness).as_deref()),
        (TaskState::Done, Some("worktree-fix-login"))
    );
    let mut unnamed = running();
    unnamed.line(tool_end(
        "call",
        json!({ "worktree": { "path": PATH, "branch": null } }),
    ));
    assert_eq!(branch(&unnamed).as_deref(), Some("fix-login"));
}

#[test]
fn does_not_label_a_subagent_that_works_in_the_conversations_own_worktree() {
    let mut harness = Harness::started();
    harness.fact(Fact::Worktree(Some(fix_login())));
    harness.lines(vec![
        tool_start("call", "Agent", json!({ "description": "Look" })),
        agent_start("call", "a1", "Look", false),
        event(json!({ "kind": "agent_worktree", "agent": "a1", "path": format!("{PATH}/src"), "branch": "other" })),
        tool_end("call", json!({ "text": "done", "worktree": { "path": PATH, "branch": "worktree-fix-login" } })),
    ]);
    assert_eq!(
        (tasks(&harness)[0].state, tasks(&harness)[0].branch.clone()),
        (TaskState::Done, None)
    );
}

#[test]
fn puts_the_row_that_says_it_started_in_a_worktree_first_and_only_once() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), tool_start("a", "Bash", json!({}))]);
    let created = Fact::StartedInWorktree {
        change: WorktreeChange::Created,
        name: "fix-login".to_owned(),
        branch: Some("worktree-fix-login".to_owned()),
        base: None,
        default_branch: None,
    };
    harness.fact(created.clone());
    assert_eq!(harness.kinds(), ["worktree", "tool"]);
    let before = harness.events.len();
    harness.fact(Fact::StartedInWorktree {
        change: WorktreeChange::Opened,
        name: "x".to_owned(),
        branch: None,
        base: None,
        default_branch: None,
    });
    assert_eq!(harness.events.len(), before);
    let mut cleared = Harness::started();
    cleared.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    cleared.line(event(
        json!({ "kind": "turn_start", "turn": "t", "session": support::NEXT_SESSION }),
    ));
    cleared.fact(created);
    assert_eq!(cleared.kinds(), Vec::<&str>::new());
}
