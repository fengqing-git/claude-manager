//! Every expectation of the desktop's `protocol.answers.test.ts`, against the Rust parser.

mod common;

use common::{assert_equal, assert_matches, event_of, parse, with};
use serde_json::{Value, json};

#[test]
fn keeps_sound_entries_best_first_as_sent_and_whether_it_was_cut() {
    let entries =
        json!([{ "path": "src/auth.rs", "isDir": false }, { "path": "src/auth/", "isDir": true }]);
    assert_equal(
        parse(
            &json!({ "type": "files", "requestId": "f-1", "entries": entries, "isPartial": true }),
        ),
        &json!({ "type": "files", "requestId": "f-1", "entries": entries, "isPartial": true }),
    );
}

#[test]
fn drops_every_entry_that_is_not_a_plain_relative_path_of_its_kind() {
    let mut entries = vec![
        json!({ "path": "/etc/passwd", "isDir": false }),
        json!({ "path": "../outside", "isDir": false }),
        json!({ "path": "src/../../outside", "isDir": false }),
        json!({ "path": "src/./a.rs", "isDir": false }),
        json!({ "path": "src//a.rs", "isDir": false }),
        json!({ "path": "a\nb", "isDir": false }),
        json!({ "path": "a\u{0007}b", "isDir": false }),
        json!({ "path": "", "isDir": false }),
        json!({ "path": "x".repeat(1025), "isDir": false }),
        json!({ "path": "src", "isDir": true }),
        json!({ "path": "src/", "isDir": false }),
        json!({ "path": "src/", "isDir": "yes" }),
        json!({ "path": 12, "isDir": false }),
        json!("src/a.rs"),
        Value::Null,
    ];
    entries.push(json!({ "path": "ok.md", "isDir": false }));
    assert_equal(
        parse(&json!({ "type": "files", "requestId": "f-2", "entries": entries })),
        &json!({ "type": "files", "requestId": "f-2", "entries": [{ "path": "ok.md", "isDir": false }], "isPartial": false }),
    );
}

#[test]
fn takes_at_most_50_entries_and_a_path_of_at_most_1024_characters() {
    let entries: Vec<Value> = (0..60)
        .map(|index| json!({ "path": format!("f{index}"), "isDir": false }))
        .collect();
    let message = parse(&json!({ "type": "files", "requestId": "f-3", "entries": entries }));
    assert_eq!(
        message.and_then(|line| line["entries"].as_array().map(Vec::len)),
        Some(50)
    );
    let longest = parse(&json!({
        "type": "files",
        "requestId": "f-4",
        "entries": [{ "path": "x".repeat(1024), "isDir": false }],
    }));
    assert_eq!(
        longest.and_then(|line| line["entries"].as_array().map(Vec::len)),
        Some(1)
    );
}

#[test]
fn refuses_an_answer_without_a_sound_request_id_or_a_list() {
    for raw in [
        json!({ "type": "files", "requestId": "F-1", "entries": [] }),
        json!({ "type": "files", "requestId": "f_1", "entries": [] }),
        json!({ "type": "files", "requestId": "f".repeat(41), "entries": [] }),
        json!({ "type": "files", "requestId": "f-1" }),
        json!({ "type": "files", "requestId": "f-1", "entries": {} }),
        json!({ "type": "files_failed" }),
        json!({ "type": "files_failed", "requestId": 7 }),
    ] {
        assert_eq!(parse(&raw), None, "{raw}");
    }
    assert_equal(
        parse(&json!({ "type": "files_failed", "requestId": "f-1" })),
        &json!({ "type": "files_failed", "requestId": "f-1" }),
    );
}

const NOTES: &str = "/home/luke/.local/share/claude-manager/session-notes/root-session";

#[test]
fn reads_the_notes_folder_when_it_is_a_plain_absolute_path() {
    assert_equal(
        parse(&json!({ "type": "notes_folder", "requestId": "n-1", "path": NOTES })),
        &json!({ "type": "notes_folder", "requestId": "n-1", "path": NOTES }),
    );
}

#[test]
fn fails_the_notes_folder_at_once_when_its_path_is_one_the_app_would_not_name_to_claude() {
    for path in [
        json!("/home/my name/notes"),
        json!("/home/luke/../root"),
        json!("notes"),
        json!(""),
        json!(7),
        Value::Null,
    ] {
        assert_equal(
            parse(&json!({ "type": "notes_folder", "requestId": "n-2", "path": path })),
            &json!({ "type": "notes_failed", "requestId": "n-2" }),
        );
    }
}

#[test]
fn takes_no_notes_answer_without_a_sound_request_id() {
    assert_eq!(
        parse(&json!({ "type": "notes_folder", "requestId": "N 1", "path": NOTES })),
        None
    );
    assert_eq!(parse(&json!({ "type": "notes_failed" })), None);
}

#[test]
fn reads_a_fill_filled_or_refused_for_one_of_its_four_reasons() {
    assert_equal(
        event_of(
            &json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": true, "refusal": null }),
        ),
        &json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": true, "refusal": null }),
    );
    for refusal in ["dialog", "no_composer", "draft", "unknown"] {
        assert_matches(
            event_of(
                &json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": false, "refusal": refusal }),
            ),
            &json!({ "refusal": refusal }),
        );
    }
    for raw in [
        json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": false, "refusal": "busy" }),
        json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": false }),
        json!({ "kind": "prompt_filled", "requestId": "p-1", "isFilled": "false", "refusal": null }),
        json!({ "kind": "prompt_filled", "isFilled": true, "refusal": null }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_a_stop_its_words_cut_to_300_characters() {
    assert_equal(
        event_of(
            &json!({ "kind": "task_stop", "requestId": "s-1", "task": "bash_7", "ok": false, "text": "x".repeat(400) }),
        ),
        &json!({ "kind": "task_stop", "requestId": "s-1", "task": "bash_7", "ok": false, "text": "x".repeat(300) }),
    );
    for raw in [
        json!({ "kind": "task_stop", "requestId": "s-1", "task": "bash_7" }),
        json!({ "kind": "task_stop", "requestId": "s-1", "task": "", "ok": true }),
        json!({ "kind": "task_stop", "requestId": "s-1", "task": "a\nb", "ok": true }),
        json!({ "kind": "task_stop", "requestId": "s-1", "task": "x".repeat(257), "ok": true }),
        json!({ "kind": "task_stop", "requestId": null, "task": "bash_7", "ok": true }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_fast_asked_for_or_typed_and_what_the_setting_is_afterwards() {
    assert_equal(
        event_of(
            &json!({ "kind": "fast", "requestId": "m-1", "isOn": true, "text": "Fast mode ON", "setting": true }),
        ),
        &json!({ "kind": "fast", "requestId": "m-1", "isOn": true, "text": "Fast mode ON", "setting": true }),
    );
    assert_equal(
        event_of(
            &json!({ "kind": "fast", "requestId": null, "isOn": null, "text": "", "setting": null }),
        ),
        &json!({ "kind": "fast", "requestId": null, "isOn": null, "text": "", "setting": null }),
    );
    assert_matches(
        event_of(
            &json!({ "kind": "fast", "requestId": null, "isOn": false, "text": "y".repeat(600), "setting": false }),
        ),
        &json!({ "text": "y".repeat(500) }),
    );
    for raw in [
        json!({ "kind": "fast", "isOn": true, "text": "", "setting": true }),
        json!({ "kind": "fast", "requestId": "M-1", "isOn": true, "text": "", "setting": true }),
        json!({ "kind": "fast", "requestId": null, "isOn": "on", "text": "", "setting": true }),
        json!({ "kind": "fast", "requestId": null, "isOn": true, "text": "", "setting": 1 }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_the_effort_the_cli_set_as_effort_left_it_auto_included() {
    assert_equal(
        event_of(
            &json!({ "kind": "effort", "requestId": "m-5", "level": "max", "text": "Set effort level to max" }),
        ),
        &json!({ "kind": "effort", "requestId": "m-5", "level": "max", "text": "Set effort level to max" }),
    );
    // One that came out after this app is taken as the CLI says it.
    for level in ["auto", "ultra"] {
        assert_equal(
            event_of(&json!({ "kind": "effort", "requestId": null, "level": level })),
            &json!({ "kind": "effort", "requestId": null, "level": level, "text": "" }),
        );
    }
    assert_equal(
        event_of(
            &json!({ "kind": "effort", "requestId": "m-5", "level": null, "text": "Unknown option" }),
        ),
        &json!({ "kind": "effort", "requestId": "m-5", "level": null, "text": "Unknown option" }),
    );
    for raw in [
        json!({ "kind": "effort", "level": "high", "text": "" }),
        json!({ "kind": "effort", "requestId": "M-5", "level": "high", "text": "" }),
        json!({ "kind": "effort", "requestId": null, "level": "High", "text": "" }),
        json!({ "kind": "effort", "requestId": null, "level": "--max", "text": "" }),
        json!({ "kind": "effort", "requestId": null, "level": "x".repeat(21), "text": "" }),
        json!({ "kind": "effort", "requestId": null, "level": 3, "text": "" }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_that_a_model_switch_let_the_prompt_cache_go_and_nothing_else_for_it() {
    assert_equal(
        event_of(&json!({
            "kind": "model",
            "requestId": "m-4",
            "model": "claude-sonnet-5-5",
            "text": "",
            "isCacheWarm": true,
            "contextTokens": 21_825,
        })),
        &json!({ "kind": "model", "requestId": "m-4", "model": "claude-sonnet-5-5", "text": "", "isCacheWarm": true }),
    );
    let cold = event_of(
        &json!({ "kind": "model", "requestId": null, "model": "claude-sonnet-5-5", "isCacheWarm": "yes" }),
    );
    assert!(cold.is_some_and(|event| event.get("isCacheWarm").is_none()));
}

#[test]
fn reads_the_sessions_model_as_model_left_it_or_as_it_moved_elsewhere() {
    assert_equal(
        event_of(
            &json!({ "kind": "model", "requestId": "m-3", "model": "claude-sonnet-5-5", "text": "Set model" }),
        ),
        &json!({ "kind": "model", "requestId": "m-3", "model": "claude-sonnet-5-5", "text": "Set model" }),
    );
    assert_equal(
        event_of(&json!({ "kind": "model", "requestId": null, "model": "claude-haiku-5-5" })),
        &json!({ "kind": "model", "requestId": null, "model": "claude-haiku-5-5", "text": "" }),
    );
    // One the CLI made itself, not the person.
    for (said, is_auto) in [(json!(true), Some(true)), (json!("yes"), None)] {
        let moved = event_of(
            &json!({ "kind": "model", "requestId": null, "model": "claude-haiku-5-5", "isAuto": said }),
        );
        let read = moved.and_then(|event| event.get("isAuto").and_then(Value::as_bool));
        assert_eq!(read, is_auto, "{said}");
    }
    assert_equal(
        event_of(
            &json!({ "kind": "model", "requestId": "m-3", "model": null, "text": "z".repeat(600) }),
        ),
        &json!({ "kind": "model", "requestId": "m-3", "model": null, "text": "z".repeat(500) }),
    );
    for raw in [
        json!({ "kind": "model", "model": "claude-sonnet-5-5", "text": "" }),
        json!({ "kind": "model", "requestId": "M-3", "model": "claude-sonnet-5-5", "text": "" }),
        json!({ "kind": "model", "requestId": null, "model": "", "text": "" }),
        json!({ "kind": "model", "requestId": null, "model": "x".repeat(257), "text": "" }),
        json!({ "kind": "model", "requestId": null, "model": 5, "text": "" }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_output_style_the_default_as_null() {
    assert_equal(
        event_of(
            &json!({ "kind": "output_style", "requestId": "m-2", "name": "Concise", "current": "Concise", "text": "" }),
        ),
        &json!({ "kind": "output_style", "requestId": "m-2", "name": "Concise", "current": "Concise", "text": "" }),
    );
    assert_matches(
        event_of(
            &json!({ "kind": "output_style", "requestId": "m-2", "name": "default", "current": null, "text": "ok" }),
        ),
        &json!({ "current": null }),
    );
    for raw in [
        json!({ "kind": "output_style", "requestId": "m-2", "name": "", "current": null }),
        json!({ "kind": "output_style", "requestId": "m-2", "name": "x".repeat(101), "current": null }),
        json!({ "kind": "output_style", "requestId": "m-2", "name": "a\tb", "current": null }),
        json!({ "kind": "output_style", "requestId": "m-2", "name": "Concise", "current": "a\u{0000}" }),
        json!({ "kind": "output_style", "requestId": "m-2", "name": "Concise", "current": 3 }),
        json!({ "kind": "output_style", "name": "Concise", "current": null }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

#[test]
fn reads_the_modes_keeping_at_most_60_sound_style_names() {
    let names = json!(["default", "Concise", "", "x".repeat(101), "a\nb", 7]);
    assert_equal(
        event_of(&json!({
            "kind": "modes",
            "fast": false,
            "outputStyle": null,
            "outputStyles": names,
            "isStyleListComplete": true,
            "isStyleLocked": false,
        })),
        &json!({
            "kind": "modes",
            "fast": false,
            "outputStyle": null,
            "outputStyles": ["default", "Concise"],
            "isStyleListComplete": true,
            "isStyleLocked": false,
        }),
    );
    let many: Vec<String> = (0..80).map(|index| format!("Style {index}")).collect();
    let modes = event_of(
        &json!({ "kind": "modes", "fast": null, "outputStyle": "Style 1", "outputStyles": many }),
    );
    assert_matches(
        modes.clone(),
        &json!({ "fast": null, "isStyleListComplete": false, "isStyleLocked": false }),
    );
    assert_eq!(
        modes.and_then(|event| event["outputStyles"].as_array().map(Vec::len)),
        Some(60)
    );
    for raw in [
        json!({ "kind": "modes", "fast": "no", "outputStyle": null, "outputStyles": [] }),
        json!({ "kind": "modes", "fast": null, "outputStyle": "", "outputStyles": [] }),
        json!({ "kind": "modes", "fast": null, "outputStyle": null }),
    ] {
        assert_eq!(event_of(&raw), None, "{raw}");
    }
}

fn turn_end() -> Value {
    json!({ "kind": "turn_end", "turn": "t1", "reason": "answer", "detail": "" })
}

#[test]
fn keeps_duration_usage_and_cost_when_the_cli_gave_them() {
    let usage = json!({ "input": 1200, "output": 8400, "cacheRead": 51000, "cacheWrite": 3100 });
    let full = with(
        &turn_end(),
        &[
            ("durationMs", Some(json!(72000))),
            ("usage", Some(usage)),
            ("costUsd", Some(json!(0.42))),
        ],
    );
    assert_equal(event_of(&full), &full);
    assert_equal(event_of(&turn_end()), &turn_end());
}

#[test]
fn leaves_out_a_number_out_of_bounds_and_still_ends_the_turn() {
    let usage = json!({ "input": 1, "output": 2, "cacheRead": 3, "cacheWrite": 4 });
    for (key, value) in [
        ("durationMs", json!(-1)),
        ("durationMs", json!(1.5)),
        ("durationMs", json!("100")),
        ("usage", with(&usage, &[("output", Some(json!(-2)))])),
        ("usage", with(&usage, &[("cacheWrite", None)])),
        ("usage", json!([1, 2, 3, 4])),
        ("costUsd", json!(-0.01)),
        ("costUsd", json!("free")),
    ] {
        assert_equal(
            event_of(&with(&turn_end(), &[(key, Some(value))])),
            &turn_end(),
        );
    }
    let free = with(&turn_end(), &[("costUsd", Some(json!(0)))]);
    assert_equal(event_of(&free), &free);
}

#[test]
fn takes_a_bridge_message_inside_an_event_for_no_event_at_all() {
    assert_eq!(
        parse(
            &json!({ "type": "event", "event": { "kind": "files", "requestId": "f-1", "entries": [] } })
        ),
        None
    );
}
