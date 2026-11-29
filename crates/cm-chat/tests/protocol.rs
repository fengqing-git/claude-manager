//! The desktop's `protocol.test.ts` against the Rust parser: `parseBridgeLine` and
//! `LineSplitter`. `ready` and `hello` are in `protocol_handshake.rs`, cards and details in
//! `protocol_cards.rs`.

mod common;

use cm_chat::wire::LineSplitter;
use common::{assert_equal, assert_matches, event_of, parse, parse_text, with};
use serde_json::{Value, json};

fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

#[test]
fn rejects_anything_that_is_not_a_known_well_formed_message() {
    for line in [
        "not json",
        "[]",
        "null",
        r#"{"type":"unknown"}"#,
        r#"{"type":"hello","protocol":"1","cli":"2.1.325"}"#,
        r#"{"type":"permission","id":"","tool":"Bash"}"#,
        r#"{"type":"event","event":{"kind":"text","turn":"t"}}"#,
        r#"{"type":"event","event":{"kind":"tool_start","id":"a"}}"#,
        r#"{"type":"event","event":{"kind":"unheard_of"}}"#,
        r#"{"type":"event","event":{"kind":"tokens"}}"#,
        r#"{"type":"event","event":{"kind":"tokens","output":"12"}}"#,
        r#"{"type":"event","event":{"kind":"tokens","output":-1}}"#,
        r#"{"type":"event","event":{"kind":"ultracode","text":"x"}}"#,
        r#"{"type":"event","event":{"kind":"ultracode","isOn":"true","text":"x"}}"#,
        r#"{"type":"event","event":{"kind":"ultracode","isOn":1,"text":"x"}}"#,
    ] {
        assert_eq!(parse_text(line), None, "{line}");
    }
}

#[test]
fn takes_a_suggested_prompt_as_one_bounded_line_and_nothing_blank_or_of_another_shape() {
    assert_equal(
        parse(&event(
            json!({ "kind": "suggestion", "text": "  run\tthe\ntests\u{0007} " }),
        )),
        &event(json!({ "kind": "suggestion", "text": "run the tests" })),
    );
    assert_equal(
        parse(&event(
            json!({ "kind": "suggestion", "text": "x".repeat(900) }),
        )),
        &event(json!({ "kind": "suggestion", "text": "x".repeat(500) })),
    );
    for text in [
        Some(json!("")),
        Some(json!(" \n ")),
        Some(json!(12)),
        Some(Value::Null),
        None,
    ] {
        let raw = with(&json!({ "kind": "suggestion" }), &[("text", text.clone())]);
        assert_eq!(parse(&event(raw)), None, "{text:?}");
    }
}

#[test]
fn tells_a_question_withdrawn_by_a_stop_from_one_moved_to_the_terminal() {
    assert_equal(
        parse_text(r#"{"type":"permission_cancel","id":"1","reason":"aborted"}"#),
        &json!({ "type": "permission_cancel", "id": "1", "reason": "aborted" }),
    );
    assert_equal(
        parse_text(r#"{"type":"permission_cancel","id":"1"}"#),
        &json!({ "type": "permission_cancel", "id": "1", "reason": "terminal" }),
    );
    assert_equal(
        parse_text(r#"{"type":"permission_cancel","id":"1","reason":"expired"}"#),
        &json!({ "type": "permission_cancel", "id": "1", "reason": "expired" }),
    );
    // A reason a newer bridge gives is a hand-over to the terminal, as any but a stop was.
    assert_equal(
        parse_text(r#"{"type":"permission_cancel","id":"1","reason":"someday"}"#),
        &json!({ "type": "permission_cancel", "id": "1", "reason": "terminal" }),
    );
}

#[test]
fn reads_an_answer_the_bridge_refused_because_its_request_expired() {
    assert_equal(
        parse_text(r#"{"type":"answer_refused","id":"7","reason":"expired"}"#),
        &json!({ "type": "answer_refused", "id": "7" }),
    );
    for line in [
        r#"{"type":"answer_refused"}"#,
        r#"{"type":"answer_refused","id":""}"#,
        r#"{"type":"answer_refused","id":7}"#,
    ] {
        assert_eq!(parse_text(line), None, "{line}");
    }
}

#[test]
fn keeps_only_sound_names_in_the_model_list() {
    assert_equal(
        parse(&event(
            json!({ "kind": "models", "options": ["opus", 7, "", "haiku"] }),
        )),
        &event(json!({ "kind": "models", "options": ["opus", "haiku"] })),
    );
}

#[test]
fn reads_what_a_subagents_request_ran_on_with_or_without_an_effort() {
    let step = |fields: &[(&str, Option<Value>)]| {
        parse(&event(with(&json!({ "kind": "agent_step" }), fields)))
    };
    assert_equal(
        step(&[
            ("agent", Some(json!("a1"))),
            ("model", Some(json!("claude-opus-5-5"))),
            ("effort", Some(json!("high"))),
        ]),
        &event(
            json!({ "kind": "agent_step", "agent": "a1", "model": "claude-opus-5-5", "effort": "high" }),
        ),
    );
    for effort in [
        None,
        Some(Value::Null),
        Some(json!("")),
        Some(json!(3)),
        Some(json!("x".repeat(257))),
    ] {
        assert_equal(
            step(&[
                ("agent", Some(json!("a1"))),
                ("model", Some(json!("claude-haiku-5-5"))),
                ("effort", effort),
            ]),
            &event(
                json!({ "kind": "agent_step", "agent": "a1", "model": "claude-haiku-5-5", "effort": null }),
            ),
        );
    }
    assert_matches(
        step(&[
            ("agent", Some(json!("a1"))),
            ("model", Some(json!("m".repeat(256)))),
        ]),
        &json!({ "event": { "model": "m".repeat(256) } }),
    );
}

#[test]
fn drops_a_subagent_step_that_does_not_say_whose_it_is_or_what_it_ran_on() {
    for fields in [
        json!({ "model": "claude-opus-5-5" }),
        json!({ "agent": "a1" }),
        json!({ "agent": "", "model": "claude-opus-5-5" }),
        json!({ "agent": "a1", "model": "" }),
        json!({ "agent": 7, "model": "claude-opus-5-5" }),
        json!({ "agent": "a1", "model": ["claude-opus-5-5"] }),
        json!({ "agent": "a".repeat(257), "model": "claude-opus-5-5" }),
        json!({ "agent": "a1", "model": "m".repeat(257) }),
    ] {
        let mut raw = fields.clone();
        raw["kind"] = json!("agent_step");
        assert_eq!(parse(&event(raw)), None, "{fields}");
    }
}

#[test]
fn reads_a_requests_token_count() {
    assert_equal(
        parse_text(r#"{"type":"event","event":{"kind":"tokens","output":12}}"#),
        &event(json!({ "kind": "tokens", "output": 12 })),
    );
}

#[test]
fn reads_an_ultracode_reply_whose_text_is_often_empty_and_is_kept_short() {
    assert_equal(
        parse_text(r#"{"type":"event","event":{"kind":"ultracode","isOn":true,"text":"done"}}"#),
        &event(json!({ "kind": "ultracode", "isOn": true, "text": "done" })),
    );
    assert_equal(
        parse_text(r#"{"type":"event","event":{"kind":"ultracode","isOn":false}}"#),
        &event(json!({ "kind": "ultracode", "isOn": false, "text": "" })),
    );
    let long = event_of(&json!({ "kind": "ultracode", "isOn": true, "text": "x".repeat(2000) }));
    assert_eq!(
        long.as_ref()
            .and_then(|event| event["text"].as_str())
            .map(str::len),
        Some(500)
    );
}

#[test]
fn reads_a_commands_arguments_kept_short_and_takes_none_for_none() {
    let base = json!({ "kind": "command_output", "name": "effort", "text": "" });
    assert_equal(
        parse(&event(with(
            &base,
            &[("args", Some(json!("ultracode on")))],
        ))),
        &event(
            json!({ "kind": "command_output", "name": "effort", "args": "ultracode on", "text": "" }),
        ),
    );
    for missing in [None, Some(json!(7)), Some(Value::Null)] {
        assert_equal(
            parse(&event(with(&base, &[("args", missing)]))),
            &event(json!({ "kind": "command_output", "name": "effort", "args": "", "text": "" })),
        );
    }
    let long = event_of(&with(&base, &[("args", Some(json!("x".repeat(2000))))]));
    assert_eq!(
        long.as_ref()
            .and_then(|event| event["args"].as_str())
            .map(str::len),
        Some(100)
    );
}

#[test]
fn keeps_to_the_fields_it_knows() {
    assert_equal(
        parse(&event(
            json!({ "kind": "text", "turn": "t", "block": "0.0", "text": "hi", "extra": "<img onerror=x>" }),
        )),
        &event(json!({ "kind": "text", "turn": "t", "block": "0.0", "text": "hi" })),
    );
}

#[test]
fn cuts_oversized_text() {
    let user =
        event_of(&json!({ "kind": "user", "text": "x".repeat(300 * 1024), "origin": "composer" }));
    assert_eq!(
        user.as_ref()
            .and_then(|event| event["text"].as_str())
            .map(str::len),
        Some(256 * 1024)
    );
}

#[test]
fn line_splitter_joins_lines_split_across_chunks_multi_byte_characters_included() {
    let mut splitter = LineSplitter::default();
    let bytes = "你好\nsecond".as_bytes();
    assert!(splitter.push(&bytes[..2]).is_empty());
    assert_eq!(splitter.push(&bytes[2..]), ["你好"]);
    assert_eq!(splitter.push(b" line\n"), ["second line"]);
}

#[test]
fn line_splitter_drops_a_line_past_the_limit_and_recovers_at_the_next_one() {
    let mut splitter = LineSplitter::new(8);
    assert!(splitter.push(b"0123456789abcdef").is_empty());
    assert_eq!(splitter.push(b"more\nok\n"), ["ok"]);
}

#[test]
fn takes_a_prompts_place_in_the_file_only_under_a_session_shaped_id() {
    let id = "33333333-2222-4333-8444-555555555555";
    assert_equal(
        parse(&event(
            json!({ "kind": "user_ref", "ref": id, "text": "hi" }),
        )),
        &event(json!({ "kind": "user_ref", "ref": id, "text": "hi" })),
    );
    for bad in [json!("../x"), json!(""), json!(7), Value::Null] {
        assert_eq!(
            parse(&event(json!({ "kind": "user_ref", "ref": bad }))),
            None
        );
    }
}

#[test]
fn reads_a_copied_session_and_fails_one_whose_id_is_not_a_session_id() {
    let id = "22222222-2222-4333-8444-555555555555";
    let line = |value: Option<Value>| {
        let base =
            json!({ "type": "session_copied", "requestId": "h-1", "prompt": "p", "images": 2.7 });
        parse(&with(&base, &[("id", value)]))
    };
    assert_equal(
        line(Some(json!(id))),
        &json!({ "type": "session_copied", "requestId": "h-1", "id": id, "prompt": "p", "images": 2 }),
    );
    assert_matches(
        line(Some(Value::Null)),
        &json!({ "type": "session_copied", "id": null }),
    );
    let failed = json!({ "type": "history_failed", "requestId": "h-1" });
    assert_equal(line(Some(json!("--dangerously-skip-permissions"))), &failed);
    assert_equal(line(None), &failed);
}
