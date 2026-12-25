//! A transcript read as `history.py` reads it: the cases of the guest's `test_history.py` and
//! `test_branch.py` that read, on the same records (`tests/fixtures/history`).
#![allow(clippy::unwrap_used)]

mod common;

use cm_chat_proto::{ImageType, ItemBody, TaskEnd, ToolCategory, ToolState, WorktreeChange};
use common::*;
use pretty_assertions::assert_eq;
use serde_json::json;

#[test]
fn maps_a_conversation() {
    let read = read(&fixture("conversation"));
    assert_eq!(read.earlier, None);
    assert_eq!(
        kinds(&read.items),
        ["user", "thinking", "text", "tool", "tool", "tool"]
    );
    let calls = calls(&read.items);
    assert_eq!(
        (calls[0].output.as_deref(), calls[0].state),
        (Some("data"), ToolState::Done)
    );
    assert_eq!(
        (calls[1].output.as_deref(), calls[1].state),
        (Some("boom"), ToolState::Error)
    );
    // No result was saved: the session ended before the call did.
    assert_eq!(
        (calls[2].output.as_deref(), calls[2].state),
        (None, ToolState::Stopped)
    );
    assert_eq!(calls[0].category, ToolCategory::Read);
    assert_eq!(calls[0].target.as_deref(), Some("a"));
    assert_eq!(calls[1].input, Some(json!({"command": "x"})));
}

#[test]
fn a_background_task_brings_its_last_word_to_the_call_that_started_it() {
    let read = read(&fixture("background_task"));
    assert_eq!(kinds(&read.items), ["user", "tool", "task"]);
    let call = calls(&read.items)[0];
    assert_eq!(
        call.output.as_deref(),
        Some("see <status>not this</status>")
    );
    let ItemBody::TaskResult {
        task,
        title,
        state,
        summary,
    } = &read.items[2].body
    else {
        panic!("a task result");
    };
    assert_eq!(
        (task.as_str(), title.as_str(), *state, summary.as_str()),
        (
            "toolu_1",
            "make",
            TaskEnd::Failed,
            "Background command \"make\" failed (exit code 2)"
        )
    );
}

#[test]
fn a_subagent_that_handed_back_shows_its_report_not_the_pointer() {
    for (case, shown) in [
        ("handback_report", "## Found it"),
        ("handback_withheld", ""),
        (
            "handback_pointer",
            "Read it there; it is not repeated here.",
        ),
    ] {
        let read = read(&fixture(case));
        assert_eq!(
            calls(&read.items)[0].output.as_deref(),
            Some(shown),
            "{case}"
        );
    }
}

#[test]
fn a_notification_is_not_taken_from_anyone_but_the_cli() {
    let read = read(&fixture("notification_from_a_person"));
    assert_eq!(kinds(&read.items), ["user"]);
}

#[test]
fn keeps_out_what_a_person_never_said() {
    assert_eq!(texts(&read(&fixture("hidden")).items), ["real"]);
}

#[test]
fn counts_images_and_drops_their_markers_and_bytes() {
    let read = read(&fixture("images_counted"));
    let ItemBody::User { text, images, .. } = &read.items[0].body else {
        panic!("a message");
    };
    assert_eq!(text, "look");
    assert_eq!(images.len(), 1);
    // Not base64 of an image this app shows: listed, without a kind or a size.
    assert_eq!(
        (images[0].media_type, images[0].bytes),
        (ImageType::Unknown, 0)
    );
    assert_eq!(read.items[0].id, "u-a");
}

#[test]
fn a_message_with_images_says_where_to_find_them() {
    let read = read(&fixture("image_reference"));
    let id = "a1b2c3d4-0000-4000-8000-000000000000";
    assert_eq!(read.items[0].id, format!("u-{id}"));
    let ItemBody::User { images, .. } = &read.items[0].body else {
        panic!("a message");
    };
    assert_eq!(images[0].id, format!("i-{id}-0"));
}

#[test]
fn what_was_pasted_is_shown_without_claude_codes_marks() {
    let mut history = open(&fixture("pasted"));
    let items = history.page(None, None).unwrap().items;
    let log =
        "Traceback (most recent call last):\n  File \"a.py\", line 3\n    boom()\n\nKeyError: 'x'";
    assert_eq!(
        texts(&items),
        [
            &format!("why does this fail?\n\n{log}"),
            "A key is missing.",
            &format!("{log}\n\n and this one?"),
            // The very same words pasted right behind are told once.
            "Fix the parser\n\nand its tests",
            "Fix the parser\n\nFix the parser.",
            "Both.",
            // The person's own.
            "what is <\\pasted_content id=\"d590\"> for?",
            "look here",
        ]
    );
    let named = [
        "u-u1",
        "a-a1-0",
        "u-u2",
        "u-n1",
        "u-n2",
        "a-a2-0",
        "u-u3",
        "u-b0000000-0000-4000-8000-000000000004",
    ];
    assert_eq!(ids(&items), named, "named by their records as ever");
    for item in &items {
        assert_eq!(&history.item(&item.id).unwrap(), item, "{}", item.id);
        let ItemBody::User {
            reference, images, ..
        } = &item.body
        else {
            continue;
        };
        let is_prompt = !item.id.starts_with("u-n");
        assert_eq!(
            reference.as_deref(),
            is_prompt.then(|| &item.id[2..]),
            "{}",
            item.id
        );
        for image in images {
            assert_eq!(history.image(&image.id, 0).unwrap().next, None);
        }
    }
}

#[test]
fn what_a_person_said_while_claude_worked_is_shown_where_claude_read_it() {
    let read = read(&fixture("said_while_working"));
    assert_eq!(
        kinds(&read.items),
        ["user", "tool", "user", "text", "tool", "user"]
    );
    assert_eq!(
        texts(&read.items),
        ["fix the build", "and the docs", "Both, then.", "like this"]
    );
    // Only the prompt of a turn is a place to go back to.
    let places: Vec<Option<&str>> = read
        .items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::User { reference, .. } => Some(reference.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(places, [Some("u1"), None, None]);
}

#[test]
fn what_was_said_on_a_line_a_rewind_left_stays_out() {
    let scratch = scratch();
    write(
        scratch.path(),
        &[
            user("a", None, json!("start")),
            assistant("b", Some("a"), json!([text_block("first answer")])),
            user("c", Some("b"), json!("abandoned")),
            user("d", Some("b"), json!("taken")),
            said_meanwhile("e", "c", "hurry"),
        ],
        b"",
    );
    assert_eq!(
        texts(&read(scratch.path()).items),
        ["start", "first answer", "taken"]
    );
}

#[test]
fn what_was_said_while_claude_worked_names_no_conversation() {
    let scratch = scratch();
    let command = "<command-name>/review</command-name>\n<command-args></command-args>";
    let mut records = vec![
        user("a", None, json!(command)),
        assistant("b", Some("a"), json!([text_block("Reading the diff.")])),
        said_meanwhile("c", "b", "and the docs"),
    ];
    write(scratch.path(), &records, b"");
    assert_eq!(
        texts(&read(scratch.path()).items).last().unwrap(),
        "and the docs"
    );
    assert_eq!(open(scratch.path()).title(), None);
    records.push(user("d", Some("c"), json!("now fix it")));
    write(scratch.path(), &records, b"");
    assert_eq!(open(scratch.path()).title().as_deref(), Some("now fix it"));
}

#[test]
fn a_reply_claude_code_made_up_itself_is_not_claudes() {
    // The placeholder of a session taken up after the person's last word, and an API error:
    // both name the synthetic model, neither is an answer.
    let read = read(&fixture("made_up_reply"));
    assert_eq!(kinds(&read.items), ["user", "tool", "user", "text"]);
    assert_eq!(texts(&read.items), ["fix it", "carry on", "Done."]);
}

#[test]
fn a_stopped_turn_is_marked() {
    assert_eq!(kinds(&read(&fixture("stopped")).items), ["user", "stopped"]);
}

#[test]
fn a_rewind_leaves_the_abandoned_branch_out() {
    assert_eq!(
        texts(&read(&fixture("rewind")).items),
        ["start", "first answer", "taken", "kept answer"]
    );
}

#[test]
fn blocks_of_one_reply_stay_together_when_they_branch() {
    let read = read(&fixture("reply_branches"));
    let shown: Vec<String> = read
        .items
        .iter()
        .map(|item| match &item.body {
            ItemBody::Tool(call) => call.output.clone().unwrap_or_default(),
            _ => texts(std::slice::from_ref(item)).concat(),
        })
        .collect();
    assert_eq!(shown, ["go", "one", "two", "done"]);
    // Calls in a row share the first one's group.
    let calls = calls(&read.items);
    assert_eq!(
        (calls[0].group.as_str(), calls[1].group.as_str()),
        ("t1", "t1")
    );
}

#[test]
fn history_before_a_compaction_stays() {
    assert_eq!(
        texts(&read(&fixture("compaction")).items),
        ["early", "early answer", "late"]
    );
}

#[test]
fn broken_and_oversized_lines_do_not_stop_the_read() {
    let read = read(&fixture("broken_lines"));
    assert_eq!(kinds(&read.items), ["user"]);
    assert_eq!(read.skipped.unreadable_lines, 2);
    assert!(!read.skipped.is_partial());
}

#[test]
fn control_characters_are_removed() {
    assert_eq!(
        texts(&read(&fixture("control_characters")).items),
        ["hi[31m there"]
    );
}

#[test]
fn long_values_are_cut_short() {
    let read = read(&fixture("long_input"));
    let input = calls(&read.items)[0].input.clone().unwrap();
    assert_eq!(input["content"].as_str().map(str::len), Some(16 * 1024));
}

#[test]
fn a_long_session_keeps_its_latest_part_and_says_so() {
    let scratch = scratch();
    let records: Vec<_> = (0..2005)
        .map(|index| {
            let parent = (index > 0).then(|| (index - 1).to_string());
            user(
                &index.to_string(),
                parent.as_deref(),
                json!(format!("m{index}")),
            )
        })
        .collect();
    write(scratch.path(), &records, b"");
    let read = read(scratch.path());
    assert_eq!(read.items.len(), 2000);
    assert_eq!(texts(&read.items).last().map(String::as_str), Some("m2004"));
    assert_eq!(texts(&read.items)[0], "m5");
    assert!(read.earlier.is_some());
}

#[test]
fn reads_the_cli_s_own_shape_of_a_conversation() {
    let read = read(&fixture("branch_conversation"));
    assert_eq!(
        texts(&read.items),
        ["one", "reply one", "two", "reply two", "three"]
    );
    let ItemBody::User { images, .. } = &read.items[2].body else {
        panic!("a message");
    };
    assert_eq!(images.len(), 1);
    assert_eq!(read.items[0].id, "u-a0000000-0000-4000-8000-000000000001");
}

#[test]
fn a_line_still_being_written_is_left_out() {
    let read = read(&fixture("half_written_line"));
    assert_eq!(texts(&read.items).last().map(String::as_str), Some("three"));
    assert_eq!(read.items.len(), 5);
}

#[test]
fn claude_s_move_into_a_worktree_shows_as_that_move() {
    let scratch = scratch();
    let input = json!({"name": "fix-login"});
    let failed = json!({"path": "/r/.claude/worktrees/x"});
    write(
        scratch.path(),
        &[
            user("u1", None, json!("go")),
            assistant(
                "a1",
                Some("u1"),
                json!([tool_use("w1", "EnterWorktree", input)]),
            ),
            user("u2", Some("a1"), json!([tool_result("w1", json!("ok"))])),
            assistant(
                "a2",
                Some("u2"),
                json!([tool_use("w2", "ExitWorktree", failed)]),
            ),
            with(
                user("u3", Some("a2"), json!([tool_result("w2", json!("no"))])),
                "message",
                json!({"content": [{"type": "tool_result", "tool_use_id": "w2", "is_error": true, "content": "no"}]}),
            ),
        ],
        b"",
    );
    let read = read(scratch.path());
    assert_eq!(kinds(&read.items), ["user", "worktree", "tool"]);
    let ItemBody::Worktree { change, name, .. } = &read.items[1].body else {
        panic!("a worktree");
    };
    assert_eq!(
        (*change, name.as_str()),
        (WorktreeChange::Entered, "fix-login")
    );
    assert_eq!(read.items[1].id, "c-w1");
    assert_eq!(calls(&read.items)[0].state, ToolState::Error);
}

#[test]
fn item_times_are_the_records_own() {
    let scratch = scratch();
    let at = "2026-11-17T08:00:00.123Z";
    write(
        scratch.path(),
        &[
            with(user("u1", None, json!("go")), "timestamp", json!(at)),
            assistant("a1", Some("u1"), json!([text_block("ok")])),
        ],
        b"",
    );
    let read = read(scratch.path());
    let at: jiff::Timestamp = at.parse().unwrap();
    // A record that says nothing takes the time of the one before it.
    assert_eq!((read.items[0].at, read.items[1].at), (at, at));
    assert!(read.items[0].order < read.items[1].order);
}
