//! Messages, streamed text, tool calls and turns: `chatModel.test.ts` and
//! `chatModel.turns.test.ts` of the desktop, against the conversation.

mod support;

use cm_chat::conversation::Fact;
use cm_chat_proto::limits::KEPT_ITEMS;
use cm_chat_proto::{
    ChatEventBody, ChatItemsQuery, ConversationState, FileChange, ItemBody, TurnTokens, Usd,
};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{
    Harness, assert_matches, event, permission, text, tool_end, tool_start, turn_end, turn_start,
    user,
};

fn assistant_texts(harness: &Harness) -> Vec<String> {
    harness
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Assistant { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn joins_streamed_text_of_one_block_and_starts_anew_for_the_next() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        text("t", "0.0", "Hel"),
        text("t", "0.0", "lo"),
        text("t", "1.0", "Again"),
    ]);
    harness.flush();
    let viewer = harness.viewer();
    assert_eq!(
        viewer.status.map(|status| status.state),
        Some(ConversationState::Replying)
    );
    assert_eq!(assistant_texts(&harness), ["Hello", "Again"]);
}

#[test]
fn appends_the_pieces_of_a_block_and_sends_it_whole_once_it_ends() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), text("t", "0.0", "Hel")]);
    let added = harness.events.len();
    harness.lines(vec![text("t", "0.0", "l"), text("t", "0.0", "o")]);
    assert_eq!(
        harness.events.len(),
        added,
        "pieces wait to be numbered together"
    );
    harness.flush();
    let appended: Vec<_> = harness.events[added..]
        .iter()
        .map(|event| event.body.clone())
        .collect();
    assert_eq!(
        appended,
        [ChatEventBody::TextAppended {
            id: "text-t-0.0".to_owned(),
            text: "lo".to_owned(),
        }]
    );
    let streaming = &harness.items()[0];
    assert_matches(
        streaming,
        json!({ "body": { "kind": "assistant", "text": "Hello", "isStreaming": true } }),
    );
    harness.line(tool_start("a", "Read", json!({ "file_path": "/w/a.rs" })));
    let items = harness.items();
    assert_matches(
        &items[0],
        json!({ "body": { "text": "Hello", "isStreaming": false } }),
    );
    assert!(matches!(
        &harness.events[harness.events.len() - 2].body,
        ChatEventBody::ItemChanged { item } if item.id == "text-t-0.0"
    ));
}

#[test]
fn keeps_the_start_of_a_long_answer_in_its_item_and_the_whole_for_its_pages() {
    let mut harness = Harness::started();
    let piece = "x".repeat(40 * 1024);
    harness.lines(vec![
        turn_start("t"),
        text("t", "0", &piece),
        text("t", "0", &piece),
        turn_end("t", "answer"),
    ]);
    let item = harness.items().remove(0);
    let ItemBody::Assistant {
        text, text_total, ..
    } = &item.body
    else {
        panic!("an answer: {item:?}");
    };
    assert_eq!((text.len(), *text_total), (64 * 1024, Some(80 * 1024)));
    let page = harness
        .conversation
        .item_text(&cm_chat_proto::ItemTextQuery {
            chat: harness.conversation.chat().clone(),
            item: item.id.clone(),
            offset: 0,
        })
        .expect("its text");
    assert_eq!((page.text.len(), page.next), (80 * 1024, None));
}

#[test]
fn settles_a_tool_on_its_end_and_marks_a_failure() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("a", "Bash", json!({ "command": "ls" })),
        tool_end("a", json!({ "isError": true, "text": "nope" })),
    ]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "kind": "tool", "state": "error", "output": "nope", "target": "ls" } }),
    );
}

#[test]
fn ends_a_turn_with_its_open_items_settled_and_says_why_it_failed() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start("a", "Bash", json!({})),
        permission("1"),
        event(
            json!({ "kind": "turn_end", "turn": "t", "reason": "error", "detail": "weekly limit" }),
        ),
    ]);
    let items = harness.items();
    assert_eq!(harness.kinds(), ["tool", "card", "notice", "turnEnd"]);
    assert_matches(&items[0], json!({ "body": { "state": "error" } }));
    assert_matches(
        &items[1],
        json!({ "body": { "state": { "state": "cancelled" } } }),
    );
    assert_matches(
        &items[2],
        json!({ "body": { "code": "turn_error", "params": { "detail": "weekly limit" } } }),
    );
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.state, ConversationState::Failed);
}

#[test]
fn calls_a_stopped_turn_stopped_and_leaves_no_question_behind_it() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start("a", "Bash", json!({})),
        permission("1"),
        json!({ "type": "permission_cancel", "id": "1", "reason": "aborted" }),
        turn_end("t", "aborted"),
    ]);
    let items = harness.items();
    assert_matches(&items[0], json!({ "body": { "state": "stopped" } }));
    assert_matches(
        &items[1],
        json!({ "body": { "state": { "state": "cancelled" } } }),
    );
    assert_matches(&items[2], json!({ "body": { "code": "turn_stopped" } }));
    assert_matches(
        &items[3],
        json!({ "body": { "kind": "turnEnd", "reason": "stopped" } }),
    );
}

#[test]
fn notes_when_a_call_started() {
    let mut harness = Harness::started();
    harness.advance(5000);
    harness.line(tool_start("a", "Read", json!({})));
    assert_eq!(harness.items()[0].at, support::at(support::START_MS + 5000));
}

#[test]
fn groups_calls_in_a_row_and_starts_a_new_group_after_words() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start("r1", "Read", json!({ "file_path": "/w/a.rs" })),
        event(json!({ "kind": "thinking", "turn": "t", "block": "1", "text": "hm" })),
        tool_start("q", "TodoWrite", json!({})),
        tool_start("r2", "Grep", json!({ "pattern": "x" })),
        text("t", "2", "Found it."),
        tool_start("e1", "Edit", json!({ "file_path": "/w/a.rs" })),
    ]);
    let groups: Vec<(String, String)> = harness
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Tool(call) => Some((call.call.clone(), call.group.clone())),
            _ => None,
        })
        .collect();
    let expected = [("r1", "r1"), ("q", "r1"), ("r2", "r1"), ("e1", "e1")];
    assert_eq!(
        groups,
        expected.map(|(call, group)| (call.to_owned(), group.to_owned()))
    );
}

#[test]
fn keeps_at_most_2000_items() {
    let mut harness = Harness::started();
    for index in 0..2100 {
        harness.line(user(&index.to_string()));
    }
    assert_eq!(harness.conversation.item_count(), KEPT_ITEMS);
    let mut cursor = "o18446744073709551615".to_owned();
    let mut oldest = None;
    loop {
        let page = harness.conversation.items_before(&ChatItemsQuery {
            chat: harness.conversation.chat().clone(),
            cursor: cursor.clone(),
            limit: None,
        });
        oldest = page.items.first().cloned().or(oldest);
        match page.earlier {
            Some(earlier) => cursor = earlier,
            None => break,
        }
    }
    assert_matches(
        &oldest.expect("an item"),
        json!({ "body": { "text": "100" } }),
    );
}

#[test]
fn gives_each_message_the_id_the_file_has_for_it_oldest_first_and_only_when_the_words_agree() {
    let reference = |n: u32| format!("00000000-0000-4000-8000-00000000000{n}");
    let mut harness = Harness::started();
    harness.lines(vec![user("ok"), user("ok"), user("second [Image #1] look")]);
    for (n, words) in [
        (1, "ok"),
        (9, "something else"),
        (2, "ok"),
        (2, "ok"),
        (3, "second   look"),
    ] {
        harness.line(event(
            json!({ "kind": "user_ref", "ref": reference(n), "text": words }),
        ));
    }
    let references: Vec<_> = harness
        .items()
        .iter()
        .map(|item| {
            harness
                .conversation
                .reference_of(&item.id)
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(
        references,
        [Some(reference(1)), Some(reference(2)), Some(reference(3))]
    );
}

#[test]
fn closes_a_turn_after_its_own_words_and_its_notice_with_the_clis_numbers() {
    let mut harness = Harness::started();
    harness.lines(vec![
        user("fix it"),
        turn_start("t"),
        event(json!({
            "kind": "turn_end", "turn": "t", "reason": "error", "detail": "limit", "durationMs": 72000,
            "usage": { "input": 1, "output": 8400, "cacheRead": 2, "cacheWrite": 3 }, "costUsd": 0.42,
        })),
    ]);
    assert_eq!(harness.kinds(), ["user", "notice", "turnEnd"]);
    let end = harness.items().remove(2);
    assert_eq!(
        end.body,
        ItemBody::TurnEnd {
            reason: cm_chat_proto::TurnEndReason::Error,
            files: Vec::new(),
            duration_ms: Some(72000),
            tokens: Some(TurnTokens {
                input: 1,
                output: 8400,
                cache_read: 2,
                cache_write: 3
            }),
            cost_usd: Some(Usd(0.42)),
        }
    );
}

#[test]
fn counts_the_files_of_this_turns_finished_edits_and_of_its_own_subagents_steps() {
    let mut harness = Harness::started();
    let patch = |path: &str| {
        json!({ "detail": { "kind": "patch", "path": path, "hunks": [
        { "oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 2, "lines": ["-a", "+b", "+c"] },
    ] } })
    };
    harness.lines(vec![
        user("earlier"),
        tool_start("old", "Edit", json!({ "file_path": "/old.rs" })),
        tool_end("old", json!({})),
        turn_start("t0"),
        turn_end("t0", "answer"),
        user("now"),
        turn_start("t"),
        tool_start("e1", "Edit", json!({ "file_path": "/a.rs" })),
        tool_end("e1", patch("/a.rs")),
        tool_start("e2", "Edit", json!({ "file_path": "/a.rs" })),
        tool_end("e2", patch("/a.rs")),
        tool_start("e3", "Write", json!({ "file_path": "/b.rs" })),
        tool_end("e3", json!({ "isError": true, "text": "denied" })),
        tool_start("ag", "Agent", json!({ "description": "helper", "prompt": "go" })),
        event(json!({ "kind": "agent_start", "tool": "ag", "agent": "a1", "description": "helper", "type": "general", "isBackground": false })),
        event(json!({ "kind": "tool_start", "id": "s1", "tool": "Write", "input": { "file_path": "/c.rs" }, "agent": "a1" })),
        tool_end("s1", json!({ "agent": "a1" })),
        event(json!({ "kind": "agent_end", "agent": "a1", "reason": "answer", "answer": "done" })),
        tool_end("ag", json!({})),
        tool_start("e4", "Edit", json!({ "file_path": "/d.rs" })),
        turn_end("t", "aborted"),
    ]);
    let ends: Vec<_> = harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::TurnEnd { files, .. } => Some(files),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 2);
    // a.rs once, c.rs from the subagent; not the failed b.rs, the stopped d.rs or the last turn's.
    let file = |path: &str, added, removed| FileChange {
        path: path.to_owned(),
        added,
        removed,
        is_created: false,
    };
    assert_eq!(ends[1], [file("/a.rs", 4, 2), file("/c.rs", 0, 0)]);
}

#[test]
fn times_the_turn_itself_and_counts_the_status_lines_tokens_when_the_cli_gave_none() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    harness.advance(1000);
    harness.line(event(json!({ "kind": "tokens", "output": 1500 })));
    harness.advance(59_000);
    harness.line(turn_end("t", "answer"));
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "durationMs": 60000, "tokens": { "input": 0, "output": 1500, "cacheRead": 0, "cacheWrite": 0 } } }),
    );
    let mut quiet = Harness::started();
    quiet.lines(vec![turn_start("t"), turn_end("t", "answer")]);
    assert!(matches!(
        &quiet.items()[0].body,
        ItemBody::TurnEnd { tokens: None, .. }
    ));
}

#[test]
fn marks_the_end_unseen_and_a_new_turn_or_the_end_of_the_session_clears_it() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), turn_end("t", "answer")]);
    assert!(harness.conversation.has_unseen_end());
    harness.line(turn_start("t2"));
    assert!(!harness.conversation.has_unseen_end());
    harness.line(turn_end("t2", "answer"));
    harness.fact(Fact::BridgeExited);
    assert!(!harness.conversation.has_unseen_end());
}

fn answering() -> Harness {
    let mut harness = Harness::started();
    assert!(!harness.conversation.is_turn_unfinished());
    harness.line(turn_start("t"));
    assert!(harness.conversation.is_turn_unfinished());
    harness
}

#[test]
fn a_turn_did_not_finish_when_what_it_ran_on_ended_first() {
    for (end, is_cut_off) in [
        (Fact::BridgeExited, true),
        (Fact::AccountStopping, true),
        (Fact::ProgramExited { is_failure: true }, true),
        // The person left, or closed its window.
        (Fact::ProgramExited { is_failure: false }, false),
    ] {
        let mut harness = answering();
        harness.fact(end.clone());
        assert!(harness.conversation.is_ended());
        let is_unfinished = harness.conversation.is_turn_unfinished();
        assert_eq!(is_unfinished, is_cut_off, "{end:?}");
    }
    for reason in ["answer", "error", "aborted"] {
        let mut harness = answering();
        harness.line(turn_end("t", reason));
        assert!(!harness.conversation.is_turn_unfinished(), "{reason}");
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert!(!harness.conversation.is_turn_unfinished(), "{reason}");
    }
}

/// The old `claude` may end only once the new one is at a turn.
#[test]
fn the_exit_a_relaunch_asked_for_cuts_no_turn_off() {
    let mut harness = Harness::started();
    let bypass = json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true });
    harness.command("k1", bypass).ok();
    harness.lines(vec![support::hello(), turn_start("t")]);
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(!harness.conversation.is_ended());
    harness.line(turn_end("t", "answer"));
    assert!(!harness.conversation.is_turn_unfinished());
}

/// A conversation taken up again whose last turn was cut off.
fn interrupted() -> Harness {
    let mut harness = Harness::new();
    let now = support::at(harness.now);
    let effects = harness.conversation.note_interrupted(now);
    harness.events.extend(effects.events);
    harness.lines(vec![support::ready(), support::hello()]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "kind": "notice", "code": "turn_interrupted" } }),
    );
    assert!(harness.conversation.is_turn_unfinished());
    harness
}

#[test]
fn a_turn_told_of_as_interrupted_did_not_finish_until_another_starts() {
    // Left as it was taken up, it stops at the same place again.
    let mut left = interrupted();
    left.fact(Fact::ProgramExited { is_failure: false });
    assert!(left.conversation.is_turn_unfinished());

    let mut went_on = interrupted();
    went_on.lines(vec![turn_start("t"), turn_end("t", "answer")]);
    assert!(!went_on.conversation.is_turn_unfinished());
}

#[test]
fn after_clear_only_a_turn_of_the_conversation_that_goes_on_counts() {
    let cleared = json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" });
    let mut harness = interrupted();
    harness.line(event(cleared));
    assert!(harness.conversation.is_clearing());
    assert!(!harness.conversation.is_turn_unfinished());
    harness.line(turn_start("t"));
    assert!(harness.conversation.is_turn_unfinished());
    // It never got a name: the conversation the viewers know is the one to be taken up.
    harness.fact(Fact::BridgeExited);
    assert!(!harness.conversation.is_clearing());
    assert!(harness.conversation.is_turn_unfinished());
}

#[test]
fn counts_a_turns_tokens_the_exact_figure_once_a_request_ends() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        text("t", "0", "abcd"),
        event(json!({ "kind": "thinking", "turn": "t", "block": "1", "text": "ef" })),
    ]);
    assert_eq!(harness.conversation.desktop().stream_chars, 6);
    harness.lines(vec![
        event(json!({ "kind": "tokens", "output": 120 })),
        event(json!({ "kind": "tokens", "output": 30 })),
    ]);
    let tokens = |harness: &Harness| harness.viewer().status.map(|status| status.turn_tokens);
    assert_eq!(tokens(&harness), Some(150));
    assert_eq!(harness.conversation.desktop().stream_chars, 0);
    harness.line(turn_start("u"));
    assert_eq!(tokens(&harness), Some(0));
}

#[test]
fn a_prompt_nobody_wrote_is_no_words_of_the_persons() {
    let mut harness = Harness::started();
    let raised = |origin: &str| {
        event(json!({ "kind": "user", "text": origin, "origin": origin, "images": 0 }))
    };
    let origins = [
        ("composer", false),
        ("bridge", false),
        ("plugin_user", false),
        ("plugin", true),
        ("scheduled", true),
        ("peer-session", true),
        ("", true),
    ];
    for (origin, _) in origins {
        harness.lines(vec![raised(origin)]);
    }
    let rows: Vec<(String, bool)> = harness
        .items()
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::User {
                text, is_automatic, ..
            } => Some((text.clone(), *is_automatic)),
            _ => None,
        })
        .collect();
    let wanted = origins.map(|(origin, is_automatic)| (origin.to_owned(), is_automatic));
    assert_eq!(rows, wanted);
}
