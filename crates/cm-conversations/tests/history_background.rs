//! Commands the CLI moved to the background, read from the record: what came of one reaches the
//! call that started it and has a row where it was told, also when the CLI told it while Claude
//! was working (an `attachment` record) and named the task only.
#![allow(clippy::unwrap_used)]

mod common;

use cm_chat_proto::{ChatItem, ItemBody, TaskEnd};
use cm_conversations::history::Read;
use common::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const FAILED: &str = "exit code 101 · 190.00 s\nstderr:\nerror[E0308]: mismatched types";
/// What the CLI says in place of an answer that costs too much to read.
const NOT_GIVEN: &str = "Error: result (48,038 characters across 1,511 lines) exceeds maximum \
    allowed tokens. Output has been saved to /home/me/a.txt.";

fn told(names: &str, status: &str, more: &str) -> String {
    format!("<task-notification>\n{names}\n<status>{status}</status>\n{more}\n</task-notification>")
}

/// The end of a call to a server: the CLI names the task alone, and calls it completed whatever
/// the answer is.
fn answered(task: &str, tool: &str, result: &str) -> String {
    let names = format!("<task-id>{task}</task-id>");
    let summary = format!("<summary>MCP task {task} ({tool}) completed.</summary>");
    let more = format!("{summary}\n<result>\n{result}\n\n</result>");
    told(&names, "completed", &more)
}

/// The end of a command on the computer.
fn completed(task: &str, result: &str) -> String {
    answered(task, "host/run", result)
}

/// Words put in among what Claude is working on.
fn put_in(uuid: &str, parent: &str, prompt: &str) -> Value {
    json!({"type": "attachment", "uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "attachment": {"type": "queued_command", "commandMode": "task-notification",
            "prompt": prompt, "origin": {"kind": "task-notification"}}})
}

fn moved(call: &str, task: &str) -> Value {
    let said = format!(
        "MCP tool \"host/run\" is still running after 120s. It was moved to the background as \
        task {task} and keeps running; you'll receive a notification with the result."
    );
    json!([tool_result(call, json!([text_block(&said)]))])
}

/// A command that is moved to the background, and what Claude goes on to do meanwhile.
fn begun() -> Vec<Value> {
    begun_with(json!({"command": "cargo build"}))
}

fn begun_with(input: Value) -> Vec<Value> {
    let build = tool_use("t1", "mcp__host__run", input);
    vec![
        user("u1", None, json!("build it")),
        assistant("a1", Some("u1"), json!([build])),
        user("u2", Some("a1"), moved("t1", "k1")),
        assistant(
            "a2",
            Some("u2"),
            json!([tool_use("t2", "Read", json!({"file_path": "/w/a.rs"}))]),
        ),
        user("u3", Some("a2"), json!([tool_result("t2", json!("fn a"))])),
    ]
}

/// As the CLI dates its records, a second apart: one without a date is of the moment it is read.
fn dated(records: &[Value]) -> Vec<Value> {
    let date = |at: usize| json!(format!("2026-03-02T10:00:{at:02}.000Z"));
    let records = records.iter().enumerate();
    records
        .map(|(at, record)| with(record.clone(), "timestamp", date(at)))
        .collect()
}

fn read_of(records: &[Value]) -> Read {
    let scratch = scratch();
    write(scratch.path(), &dated(records), b"");
    read(scratch.path())
}

/// Each end's id, task, title, state and summary.
fn ends(items: &[ChatItem]) -> Vec<(&str, &str, &str, TaskEnd, &str)> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::TaskResult {
                task,
                title,
                state,
                summary,
            } => Some((
                item.id.as_str(),
                task.as_str(),
                title.as_str(),
                *state,
                summary.as_str(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn an_end_told_while_claude_worked_reaches_the_call_the_task_came_from() {
    let mut records = begun();
    records.extend([
        put_in("n1", "u3", &completed("k1", FAILED)),
        json!({"type": "attachment", "uuid": "n2", "parentUuid": "n1", "attachment": {"type": "todo_reminder"}}),
        assistant("a3", Some("n2"), json!([text_block("It failed.")])),
    ]);
    let read = read_of(&records);
    assert_eq!(kinds(&read.items), ["user", "tool", "tool", "task", "text"]);
    let output = calls(&read.items)[0].output.clone().unwrap();
    assert_eq!(output.trim(), FAILED);
    assert_eq!(
        ends(&read.items),
        [(
            "r-t1",
            "t1",
            "cargo build",
            TaskEnd::Failed,
            "MCP task k1 (host/run) completed."
        )]
    );
}

#[test]
fn a_command_on_the_computer_says_itself_how_it_left() {
    for (answer, state) in [
        ("exit code 0 · 1.00 s\nstdout:\nexit code 2", TaskEnd::Done),
        ("exit code 0", TaskEnd::Done),
        ("exit code 1 · 1.00 s", TaskEnd::Failed),
        ("exit code -1073741510 · 1.00 s", TaskEnd::Failed),
        ("killed by signal 9 · 1.00 s", TaskEnd::Failed),
        (
            "timed out after 600 s; it and what it started were stopped · 600.10 s",
            TaskEnd::Failed,
        ),
        // It is over, and nobody says more than that.
        ("Done in 3 s", TaskEnd::Unknown),
        (NOT_GIVEN, TaskEnd::Unknown),
        ("", TaskEnd::Unknown),
    ] {
        let mut records = begun();
        records.push(put_in("n1", "u3", &completed("k1", answer)));
        let read = read_of(&records);
        assert_eq!(ends(&read.items)[0].3, state, "{answer}");
        assert_eq!(
            calls(&read.items)[0].output.as_deref().map(str::trim),
            Some(answer)
        );
    }
    let mut unanswered = begun();
    let names = "<task-id>k1</task-id>";
    let summary = "<summary>MCP task k1 (host/run) completed.</summary>";
    unanswered.push(put_in("n1", "u3", &told(names, "completed", summary)));
    assert_eq!(ends(&read_of(&unanswered).items)[0].3, TaskEnd::Unknown);

    // Where the CLI does not say what ended, nothing is known of it but that it began.
    let mut unnamed = begun();
    let end = completed("k1", FAILED).replace(" (host/run)", "");
    unnamed.push(put_in("n1", "u3", &end));
    assert_eq!(read_of(&unnamed).items, read_of(&begun()).items);
}

#[test]
fn a_look_that_found_nothing_is_done_wherever_the_reading_begins() {
    let end_of = |input: Value, answer: &str| {
        let mut records = begun_with(input);
        records.push(put_in("n1", "u3", &completed("k1", answer)));
        ends(&read_of(&records).items)[0].3
    };
    let long = format!("cd /w && ls {} && grep -rn nothing src", "a ".repeat(400));
    for (command, code, state) in [
        ("cat log | grep nothing", 1, TaskEnd::Done),
        (&long, 1, TaskEnd::Done),
        ("cat log | grep nothing", 2, TaskEnd::Failed),
        ("cargo build", 1, TaskEnd::Failed),
        ("pnpm test && grep nothing log", 1, TaskEnd::Unknown),
    ] {
        let answer = format!("exit code {code} · 130.00 s");
        let end = end_of(json!({"command": command}), &answer);
        assert_eq!(end, state, "{command}");
    }
    assert_eq!(end_of(json!({}), "exit code 1 · 130.00 s"), TaskEnd::Failed);

    // The page it was told on need not hold the call.
    let mut records = begun_with(json!({"command": "cat log | grep nothing"}));
    records.push(put_in(
        "n1",
        "u3",
        &completed("k1", "exit code 1 · 130.00 s"),
    ));
    let scratch = scratch();
    write(scratch.path(), &dated(&records), b"");
    let page = open(scratch.path()).page(None, Some(1)).unwrap();
    assert_eq!(kinds(&page.items), ["task"]);
    assert_eq!(ends(&page.items)[0].3, TaskEnd::Done);
}

#[test]
fn a_command_on_the_computer_is_judged_the_same_when_its_end_names_its_call() {
    let named = |end: String, call: &str| {
        end.replace(
            "<status>",
            &format!("<tool-use-id>{call}</tool-use-id>\n<status>"),
        )
    };
    for (end, state) in [
        (named(completed("k1", FAILED), "t1"), TaskEnd::Failed),
        (named(completed("k1", NOT_GIVEN), "t1"), TaskEnd::Unknown),
        // Of a call that is not in the record, there is no telling what the 1 means.
        (
            named(completed("k9", "exit code 1 · 1.00 s"), "t9"),
            TaskEnd::Failed,
        ),
        (
            named(answered("k1", "docs/search", FAILED), "t1"),
            TaskEnd::Done,
        ),
    ] {
        let mut records = begun();
        records.push(put_in("n1", "u3", &end));
        assert_eq!(ends(&read_of(&records).items)[0].3, state, "{end}");
    }
}

#[test]
fn a_command_that_only_began_has_no_end_and_its_call_says_so() {
    let waits = "MCP tool \"host/job_start\" is still running after 120s. It was moved to the \
        background as task k1 and keeps running; you'll receive a notification with the result.";
    let begun = [
        user("u1", None, json!("build it")),
        assistant(
            "a1",
            Some("u1"),
            json!([tool_use(
                "t1",
                "mcp__host__job_start",
                json!({"command": "cargo build"})
            )]),
        ),
        user("u2", Some("a1"), json!([tool_result("t1", json!(waits))])),
    ];
    let read_with = |end: &str| {
        let mut records = begun.to_vec();
        records.push(put_in("n1", "u2", end));
        records.push(assistant("a2", Some("n1"), json!([text_block("It goes.")])));
        read_of(&records)
    };
    let started = "started job j1 (pid 42); read its output with job_read";
    let read = read_with(&answered("k1", "host/job_start", started));
    assert_eq!(kinds(&read.items), ["user", "tool", "text"]);
    let output = calls(&read.items)[0].output.clone().unwrap();
    assert_eq!(output.trim(), started);

    // It never did: that is an end.
    let refused = answered(
        "k1",
        "host/job_start",
        "Task failed: two builds are running",
    )
    .replace("completed", "failed");
    let read = read_with(&refused);
    assert_eq!(kinds(&read.items), ["user", "tool", "task", "text"]);
    assert_eq!(ends(&read.items)[0].3, TaskEnd::Failed);
}

#[test]
fn any_other_end_is_what_the_cli_calls_it() {
    let named = "<task-id>k1</task-id>\n<tool-use-id>t1</tool-use-id>";
    let result = format!("<result>\n{FAILED}\n</result>");
    for (end, state) in [
        (answered("k1", "docs/search", FAILED), TaskEnd::Done),
        (told(named, "completed", &result), TaskEnd::Done),
        (told(named, "killed", &result), TaskEnd::Stopped),
        (
            completed("k1", FAILED).replace("<status>completed", "<status>killed"),
            TaskEnd::Stopped,
        ),
    ] {
        let mut records = begun();
        records.push(put_in("n1", "u3", &end));
        assert_eq!(ends(&read_of(&records).items)[0].3, state, "{end}");
    }
}

#[test]
fn an_end_told_last_is_shown_though_no_message_follows_it() {
    let mut records = begun();
    records.push(put_in("n1", "u3", &completed("k1", FAILED)));
    let whole = read_of(&records);
    assert_eq!(kinds(&whole.items), ["user", "tool", "tool", "task"]);

    // The same when it comes while the conversation is open.
    let scratch = scratch();
    let mut records = dated(&records);
    let end = records.pop().unwrap();
    write(scratch.path(), &records, b"");
    let mut history = open(scratch.path());
    let before = history.page(None, None).unwrap();
    assert_eq!(kinds(&before.items), ["user", "tool", "tool"]);
    append(scratch.path(), &[end]);
    assert_eq!(history.page(None, None).unwrap().items, whole.items);
}

#[test]
fn a_message_of_its_own_names_the_task_the_same_way() {
    let mut records = begun();
    let told = user("n1", Some("u3"), json!(completed("k1", FAILED)));
    records.push(with(told, "origin", json!({"kind": "task-notification"})));
    let read = read_of(&records);
    assert_eq!(kinds(&read.items), ["user", "tool", "tool", "task"]);
    assert_eq!(ends(&read.items)[0].1, "t1");
}

#[test]
fn a_command_in_the_account_s_linux_is_named_by_its_call() {
    let left = "Command did not complete within its 2m timeout and was moved to the background \
        (ID: b1). Output is being written to: /tmp/b1.output.";
    let names = "<task-id>b1</task-id>\n<tool-use-id>t1</tool-use-id>";
    let summary = "Background command \"Run the tests\" failed with exit code 5";
    let read = read_of(&[
        user("u1", None, json!("test it")),
        assistant(
            "a1",
            Some("u1"),
            json!([tool_use("t1", "Bash", json!({"command": "pnpm test"}))]),
        ),
        user("u2", Some("a1"), json!([tool_result("t1", json!(left))])),
        put_in(
            "n1",
            "u2",
            &told(names, "failed", &format!("<summary>{summary}</summary>")),
        ),
        assistant("a2", Some("n1"), json!([text_block("Five of them fail.")])),
    ]);
    assert_eq!(kinds(&read.items), ["user", "tool", "task", "text"]);
    assert_eq!(calls(&read.items)[0].output.as_deref(), Some(left));
    assert_eq!(
        ends(&read.items),
        [("r-t1", "t1", "pnpm test", TaskEnd::Failed, summary)]
    );
}

#[test]
fn an_end_no_call_here_is_known_to_have_led_to_is_left_out() {
    let plain = read_of(&begun());
    for other in [
        // Another task, a task no one names, and one whose end says no state.
        completed("k2", FAILED),
        completed("", FAILED),
        "<task-notification><task-id>k1</task-id></task-notification>".to_owned(),
    ] {
        let mut records = begun();
        records.push(put_in("n1", "u3", &other));
        assert_eq!(read_of(&records).items, plain.items, "{other}");
    }
}

#[test]
fn what_an_older_claude_code_put_in_reads_as_before() {
    let end = completed("k1", FAILED);
    let named = end.replace("<status>", "<tool-use-id>t1</tool-use-id>\n<status>");
    let plain = read_of(&begun());
    for attachment in [
        // Without a word on whose it is, as before the CLI wrote that down.
        json!({"type": "queued_command", "commandMode": "task-notification", "prompt": named}),
        json!({"type": "queued_command", "commandMode": "prompt", "prompt": "and the docs"}),
        json!({"type": "queued_command", "prompt": named, "origin": {"kind": "human"}}),
        json!({"type": "todo_reminder", "content": [], "itemCount": 0}),
        json!({"type": "file", "filename": "/w/a.rs", "content": {"type": "text"}}),
        json!("loose"),
        json!(null),
    ] {
        let mut records = begun();
        records.push(
            json!({"type": "attachment", "uuid": "n1", "parentUuid": "u3", "attachment": attachment}),
        );
        assert_eq!(read_of(&records).items, plain.items, "{attachment}");
        records.push(assistant("a3", Some("n1"), json!([text_block("Done.")])));
        let read = read_of(&records);
        assert_eq!(kinds(&read.items), ["user", "tool", "tool", "text"]);
        assert_eq!(read.items[..3], plain.items[..], "{attachment}");
    }
}

#[test]
fn an_end_told_to_what_a_rewind_left_behind_does_not_bring_that_back() {
    let mut records = begun();
    records.extend([
        user("u4", Some("u1"), json!("leave it")),
        assistant("a4", Some("u4"), json!([text_block("Left as it was.")])),
        put_in("n1", "u3", &completed("k1", FAILED)),
    ]);
    let read = read_of(&records);
    assert_eq!(
        texts(&read.items),
        ["build it", "leave it", "Left as it was."]
    );
    assert_eq!(kinds(&read.items), ["user", "user", "text"]);
}

#[test]
fn a_task_told_of_twice_has_one_row_where_it_was_told_last() {
    let mut records = begun();
    records.extend([
        put_in("n1", "u3", &completed("k1", "exit code 0 · 1.00 s")),
        assistant("a3", Some("n1"), json!([text_block("Done?")])),
        put_in("n2", "a3", &completed("k1", FAILED)),
        assistant("a4", Some("n2"), json!([text_block("No.")])),
    ]);
    let read = read_of(&records);
    assert_eq!(
        kinds(&read.items),
        ["user", "tool", "tool", "text", "task", "text"]
    );
    let output = calls(&read.items)[0].output.clone().unwrap();
    assert_eq!(output.trim(), FAILED);
}
