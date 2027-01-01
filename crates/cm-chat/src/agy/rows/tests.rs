use pretty_assertions::assert_eq;

use super::*;
use crate::agy::approval::{Approval, Asker};
use crate::agy::call::Call;
use cm_chat_proto::ToolDetail;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a time")
}

fn shown(told: Value, left: Left) -> (ToolCall, Option<String>) {
    let call = Call::new(&told, at(1)).expect("a call");
    let servers = ["cm".to_owned(), "cm_more".to_owned()];
    row_of(&call, "row", &servers, left)
}

fn command(said: &str, code: Option<i64>, status: &str) -> ToolCall {
    let told = json!({
        "toolCallId": "c1",
        "name": "run_command",
        "status": status,
        "rawInput": { "CommandLine": "echo hi\necho", "toolSummary": "Say hi" },
        "rawOutput": { "output": said, "exit_code": code },
    });
    shown(told, Left::Running).0
}

#[test]
fn a_command_shows_what_it_said_without_the_lines_around_it() {
    let row = command(
        "Command exited with code 0.\n\nCommand output:\nhi\r\nthere\r\n",
        Some(0),
        "completed",
    );
    assert_eq!(row.name, "Bash");
    assert_eq!(row.category, ToolCategory::Command);
    assert_eq!(row.state, ToolState::Done);
    assert_eq!(row.output.as_deref(), Some("hi\nthere\n"));
    let Some(ToolDetail::Bash { stdout, .. }) = row.detail else {
        panic!("no detail");
    };
    assert_eq!(stdout, "hi\nthere\n");
    let input = json!({ "command": "echo hi\necho", "description": "Say hi" });
    assert_eq!(row.input, Some(input));

    let row = command(
        "Duration: 5s\nCommand exited with code 0.\n\nNo output from the command.",
        Some(0),
        "completed",
    );
    assert_eq!(row.output.as_deref(), Some(""));
}

#[test]
fn a_command_that_fails_says_so_as_claudes_does() {
    let said = "Command exited with code 3.\n\nCommand output:\nno\n";
    let row = command(said, Some(3), "completed");
    assert_eq!(row.state, ToolState::Error);
    assert_eq!(row.output.as_deref(), Some("Exit code 3\nno"));
    assert_eq!(row.detail, None);

    let said = "Command was terminated by signal or canceled.\n\nCommand output:\nhalf";
    let row = command(said, Some(-1), "failed");
    assert_eq!(row.state, ToolState::Stopped);
    assert_eq!(row.output.as_deref(), Some("half"));
}

#[test]
fn output_that_looks_like_the_lines_around_it_stays() {
    let said = "one\nCommand output:\ntwo";
    assert_eq!(
        command(said, Some(0), "completed").output.as_deref(),
        Some(said)
    );
    let said = "Command exited with code 0.\n\nCommand output:\nCommand output:\nNo output from the command.";
    let expected = "Command output:\nNo output from the command.";
    assert_eq!(
        command(said, Some(0), "completed").output.as_deref(),
        Some(expected)
    );
}

#[test]
fn a_file_shows_what_changed_in_it() {
    let told = json!({
        "toolCallId": "e1",
        "name": "edit_file",
        "status": "completed",
        "rawInput": { "Path": "/work/a.txt", "Edits": [
            { "Target": "one", "Replacement": "1" }, { "Target": "two", "Replacement": "2" },
        ] },
        "rawOutput": {},
        "content": [{ "type": "diff", "path": "/work/a.txt", "oldText": "one\ntwo\n", "newText": "1\n2\n" }],
    });
    let (row, _) = shown(told, Left::Running);
    assert_eq!(row.name, "Edit");
    let change = row.file_change.expect("a change");
    assert_eq!(
        (change.added, change.removed, change.is_created),
        (2, 2, false)
    );
    let input = json!({
        "file_path": "/work/a.txt", "old_string": "one\ntwo", "new_string": "1\n2",
        "replace_all": true,
    });
    assert_eq!(row.input, Some(input));
    assert_eq!(row.target.as_deref(), Some("a.txt"));

    let told = json!({
        "toolCallId": "w1",
        "name": "write_file",
        "status": "completed",
        "rawInput": { "Path": "/work/b.txt", "Content": "new\n" },
        "content": [{ "type": "diff", "path": "/work/b.txt", "newText": "new\n" }],
    });
    let (row, _) = shown(told, Left::Running);
    assert_eq!(row.name, "Write");
    let change = row.file_change.expect("a change");
    assert_eq!(
        (change.added, change.removed, change.is_created),
        (1, 0, true)
    );
}

/// `agy` shows each change once as it asks, and then makes it wherever the file reads so.
#[test]
fn an_edit_says_that_it_is_made_at_every_place() {
    let asker = Asker {
        servers: &[],
        cwd: "/work",
        agent: None,
    };
    for args in [
        json!({ "Path": "/work/a.txt", "Target": "one", "Replacement": "1" }),
        json!({ "Path": "/work/a.txt", "Edits": [
            { "Target": "one", "Replacement": "1" }, { "Target": "two", "Replacement": "2" },
        ] }),
    ] {
        let told = json!({ "toolCallId": "e1", "name": "edit_file", "rawInput": args });
        let call = Call::new(&told, at(1)).expect("a call");
        let (row, _) = row_of(&call, "row", &[], Left::Running);
        let card = Approval::of(&call, asker);
        for input in [row.input.expect("what it was given"), card.input] {
            assert_eq!(input["replace_all"], true, "{input}");
        }
    }
}

#[test]
fn a_call_that_was_turned_down_never_ran() {
    let refused = "permission check failed for write_file(\"/work/a\"): user denied permission";
    let told = json!({
        "toolCallId": "w1", "name": "write_file", "status": "failed", "rawOutput": refused,
        "rawInput": { "Path": "/work/a", "Content": "" },
    });
    let (row, _) = shown(told, Left::Running);
    assert_eq!((row.state, row.is_refused), (ToolState::Stopped, true));
    assert_eq!(row.file_change, None);
    let told = json!({
        "toolCallId": "w1", "name": "write_file", "status": "failed",
        "rawOutput": "/work/a already exists.",
    });
    let (row, _) = shown(told, Left::Running);
    assert_eq!((row.state, row.is_refused), (ToolState::Error, false));
    assert_eq!(row.output.as_deref(), Some("/work/a already exists."));
}

#[test]
fn tools_of_a_server_bear_its_name_however_they_are_called() {
    let through = json!({
        "toolCallId": "m1", "name": "call_mcp_tool",
        "rawInput": { "ServerName": "cm", "ToolName": "echo", "Arguments": { "text": "hi" } },
    });
    let (row, _) = shown(through, Left::Running);
    assert_eq!(row.name, "mcp__cm__echo");
    assert_eq!(row.input, Some(json!({ "text": "hi" })));
    let named = |name: &str| {
        let told = json!({ "toolCallId": "m1", "name": name, "rawInput": { "text": "hi" } });
        shown(told, Left::Running).0.name
    };
    assert_eq!(named("mcp_cm_echo"), "mcp__cm__echo");
    // The longer name is the server's.
    assert_eq!(named("mcp_cm_more_echo"), "mcp__cm_more__echo");
    assert_eq!(named("mcp_other_echo"), "mcp_other_echo");
    assert_eq!(named("update_steps"), "update_steps");
}

/// Two that read the same: only by its full name is one of them allowed.
#[test]
fn the_apps_own_servers_are_shown_by_their_plain_names() {
    let of = |name: &str, args: Value| {
        let told = json!({ "toolCallId": "m1", "name": name, "rawInput": args });
        let call = Call::new(&told, Timestamp::UNIX_EPOCH).expect("a call");
        let servers = ["claude-manager_cm".to_owned()];
        (known(&call, &servers).tool, full_name(&call, &servers))
    };
    let through = |server: &str| {
        let args = json!({ "ServerName": server, "ToolName": "run" });
        of("call_mcp_tool", args)
    };
    let shown = "mcp__host__run".to_owned();
    let own = "mcp__claude-manager_host__run".to_owned();
    assert_eq!(through("claude-manager_host"), (shown.clone(), own));
    assert_eq!(through("host"), (shown.clone(), shown));
    let eager = of("mcp_claude-manager_cm_echo", json!({}));
    assert_eq!(eager.0, "mcp__cm__echo");
}

#[test]
fn what_did_not_end_reads_as_its_turn_left_it() {
    let told = json!({ "toolCallId": "c1", "name": "run_command", "status": "in_progress" });
    for (left, state) in [
        (Left::Running, ToolState::Running),
        (Left::Behind, ToolState::Done),
        (Left::Stopped, ToolState::Stopped),
    ] {
        let (row, _) = shown(told.clone(), left);
        assert_eq!((row.state, row.output, row.ended_at), (state, None, None));
    }
}

#[test]
fn a_long_output_is_kept_whole_beside_the_row() {
    let whole = "line\n".repeat(20_000);
    let told = json!({
        "toolCallId": "r1", "name": "read_file", "status": "completed", "rawOutput": whole,
        "rawInput": { "Path": "/work/a", "StartLine": 3, "EndLine": 7 },
    });
    let (row, full) = shown(told, Left::Running);
    assert_eq!(full.as_deref(), Some(whole.as_str()));
    assert!(
        row.output
            .is_some_and(|output| output.len() <= MAX_TOOL_OUTPUT_BYTES)
    );
    assert_eq!(
        row.output_total,
        u32::try_from(whole.len()).ok().or(row.output_total)
    );
    let input = json!({ "file_path": "/work/a", "offset": 3, "limit": 5 });
    assert_eq!(row.input, Some(input));
}
