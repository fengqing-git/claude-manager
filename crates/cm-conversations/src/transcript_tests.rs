use std::io::Cursor;

use serde_json::json;

use super::*;

fn user(text: &str) -> serde_json::Value {
    json!({
        "type": "user",
        "cwd": "/Users/me/app",
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": text}
    })
}

/// A record of a conversation that ran by `entrypoint`.
fn ran(entrypoint: &str, text: &str) -> serde_json::Value {
    let mut record = user(text);
    record["entrypoint"] = entrypoint.into();
    record
}

fn lines(records: &[serde_json::Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for record in records {
        bytes.extend_from_slice(record.to_string().as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

fn read(bytes: &[u8]) -> TranscriptScan {
    TranscriptScan::read(&mut Cursor::new(bytes), bytes.len() as u64).unwrap()
}

fn grow(scan: &mut TranscriptScan, bytes: &[u8]) {
    scan.grow(&mut Cursor::new(bytes), bytes.len() as u64)
        .unwrap();
}

#[test]
fn the_head_says_where_when_and_what_it_started_with() {
    let scan = read(&lines(&[
        json!({"type": "mode", "mode": "default"}),
        json!({"type": "user", "isMeta": true, "message": {"content": "setup"}}),
        user("<pasted_content id=\"1\">\nTraceback\n</pasted_content>\n幫我看"),
    ]));
    let transcript = &scan.transcript;
    assert_eq!(transcript.cwd.as_deref(), Some("/Users/me/app"));
    assert_eq!(
        transcript.created_at.as_deref(),
        Some("2026-11-17T08:00:00.000Z")
    );
    assert_eq!(
        transcript.prompt,
        Some(PromptTitle {
            title: Some("幫我看".into()),
            is_paste_only: false
        })
    );
    assert!(transcript.is_conversation());
    assert_eq!(transcript.titles.best(), (None, false));
}

#[test]
fn a_given_name_comes_before_a_made_up_one_then_a_summary() {
    let first = user("first");
    let made_up = read(&lines(&[
        first.clone(),
        json!({"type": "summary", "summary": "Old summary"}),
        json!({"type": "ai-title", "aiTitle": "Old"}),
        json!({"type": "ai-title", "aiTitle": "New"}),
    ]));
    assert_eq!(made_up.transcript.titles.best(), (Some("New"), false));
    let given = read(&lines(&[
        first.clone(),
        json!({"type": "custom-title", "customTitle": "Mine"}),
        json!({"type": "ai-title", "aiTitle": "Later"}),
    ]));
    assert_eq!(given.transcript.titles.best(), (Some("Mine"), true));
    let summary = read(&lines(&[
        first.clone(),
        json!({"type": "summary", "summary": "  Fixed\nthe build  "}),
    ]));
    assert_eq!(
        summary.transcript.titles.best(),
        (Some("Fixed the build"), false)
    );
    // The same words inside a conversation are not a title.
    let decoy = read(&lines(&[
        first,
        json!({"type": "ai-title", "aiTitle": "Real"}),
        user("talking about \"ai-title\" here"),
        json!({"type": "user", "message": {"content": "x"}, "aiTitle": "Fake", "note": "ai-title"}),
    ]));
    assert_eq!(decoy.transcript.titles.best(), (Some("Real"), false));
}

#[test]
fn a_transcript_nobody_wrote_in_is_no_conversation() {
    let empty = read(&lines(&[
        json!({"type": "mode", "mode": "default"}),
        json!({"type": "user", "isMeta": true, "message": {"content": "setup"}}),
        json!({"type": "user", "message": {"content": "<command-name>/model</command-name>"}}),
    ]));
    assert!(!empty.transcript.is_conversation());
    let named = read(&lines(&[
        json!({"type": "custom-title", "customTitle": "Plans"}),
    ]));
    assert!(named.transcript.is_conversation(), "a name makes it one");
    assert!(read(b"").is_empty());
}

#[test]
fn growing_reads_only_what_was_added() {
    let mut bytes = lines(&[json!({"type": "mode", "mode": "default"})]);
    let mut scan = read(&bytes);
    assert!(!scan.transcript.is_conversation());

    // The first message is still being written.
    let whole = user("Fix the login").to_string();
    let (start, rest) = whole.split_at(20);
    bytes.extend_from_slice(start.as_bytes());
    grow(&mut scan, &bytes);
    assert!(!scan.transcript.is_conversation());
    bytes.extend_from_slice(rest.as_bytes());
    bytes.push(b'\n');
    grow(&mut scan, &bytes);
    assert_eq!(
        scan.transcript.prompt.as_ref().unwrap().title.as_deref(),
        Some("Fix the login")
    );
    assert_eq!(scan.len(), bytes.len() as u64);

    bytes.extend(lines(&[
        json!({"type": "ai-title", "aiTitle": "Login fix"}),
    ]));
    grow(&mut scan, &bytes);
    assert_eq!(scan.transcript.titles.best(), (Some("Login fix"), false));
    bytes.extend(lines(&[
        json!({"type": "custom-title", "customTitle": "Mine"}),
        json!({"type": "ai-title", "aiTitle": "Newer"}),
    ]));
    grow(&mut scan, &bytes);
    assert_eq!(scan.transcript.titles.best(), (Some("Mine"), true));
    assert_eq!(scan.transcript.titles.ai.as_deref(), Some("Newer"));
    assert_eq!(scan, read(&bytes), "the same as reading it whole");

    // A transcript that got shorter was replaced: it is read again.
    let other = lines(&[user("Other")]);
    grow(&mut scan, &other);
    assert_eq!(scan, read(&other));
}

#[test]
fn a_record_without_its_line_break_is_read() {
    let bytes = user("No newline").to_string().into_bytes();
    let scan = read(&bytes);
    assert_eq!(
        scan.transcript.prompt.unwrap().title.as_deref(),
        Some("No newline")
    );
}

#[test]
fn only_the_head_and_the_tail_are_read() {
    let filler = json!({"type": "assistant", "message": {"content": "x".repeat(64 * 1024)}});
    let mut records = vec![json!({"type": "custom-title", "customTitle": "Too early"})];
    records.extend(std::iter::repeat_n(filler.clone(), 20));
    records.push(user("Too late"));
    records.extend(std::iter::repeat_n(filler, 70));
    records.push(json!({"type": "ai-title", "aiTitle": "Near the end"}));
    let bytes = lines(&records);
    assert!(bytes.len() as u64 > HEAD_SCAN + TAIL_SCAN);
    let scan = read(&bytes);
    assert_eq!(scan.transcript.prompt, None, "past the head");
    assert_eq!(scan.transcript.titles.custom, None, "before the tail");
    assert_eq!(scan.transcript.titles.best(), (Some("Near the end"), false));
    assert_eq!(scan.transcript.cwd, None, "only the late message names it");
}

#[test]
fn a_conversation_that_only_ran_headless_is_headless() {
    let headless = read(&lines(&[
        json!({"type": "queue-operation", "operation": "enqueue"}),
        ran("sdk-cli", "Review the diff"),
        json!({"type": "assistant", "entrypoint": "sdk-cli", "message": {"content": "Done"}}),
    ]));
    assert!(headless.transcript.is_headless());
    let sdk = read(&lines(&[ran("sdk-ts", "Run the job")]));
    assert!(sdk.transcript.is_headless());

    for entrypoint in ["cli", "claude-desktop", "claude-vscode"] {
        let interactive = read(&lines(&[ran(entrypoint, "Hi")]));
        assert_eq!(
            interactive.transcript.launch,
            Launch::Interactive,
            "{entrypoint}"
        );
        assert!(!interactive.transcript.is_headless());
    }
    let older = read(&lines(&[user("Before entrypoints")]));
    assert_eq!(older.transcript.launch, Launch::Unknown);
    assert!(
        !older.transcript.is_headless(),
        "nothing says it ran headless"
    );
}

#[test]
fn taken_up_interactively_later_it_is_not_headless() {
    // In the tail only: past the head, which stops at the first message.
    let resumed = read(&lines(&[
        ran("sdk-cli", "Start"),
        ran("sdk-cli", "More"),
        json!({"type": "assistant", "entrypoint": "cli", "message": {"content": "Back"}}),
    ]));
    assert!(!resumed.transcript.is_headless());

    let mut bytes = lines(&[ran("sdk-cli", "Start")]);
    let mut scan = read(&bytes);
    assert!(scan.transcript.is_headless());
    bytes.extend(lines(&[ran("sdk-cli", "Again")]));
    grow(&mut scan, &bytes);
    assert!(scan.transcript.is_headless());
    // Resumed at a terminal: the record is still being written, then whole.
    let whole = ran("cli", "Now by hand").to_string();
    let (start, rest) = whole.split_at(whole.find("\"entrypoint\"").unwrap() + 15);
    bytes.extend_from_slice(start.as_bytes());
    grow(&mut scan, &bytes);
    assert!(scan.transcript.is_headless(), "a cut name is not read");
    bytes.extend_from_slice(rest.as_bytes());
    bytes.push(b'\n');
    grow(&mut scan, &bytes);
    assert!(!scan.transcript.is_headless());
    assert_eq!(scan, read(&bytes), "the same as reading it whole");
}

#[test]
fn an_entrypoint_written_in_a_message_does_not_count() {
    let said = r#"{"type":"user","entrypoint":"cli"} or "entrypoint": "cli""#;
    let headless = read(&lines(&[
        ran("sdk-cli", said),
        ran("sdk-cli", "next"),
        json!({"type": "assistant", "entrypoint": "sdk-cli", "message": {"content": said}}),
    ]));
    assert!(headless.transcript.is_headless());
}

#[test]
fn only_the_head_and_the_tail_say_how_it_ran() {
    let filler = json!({"type": "assistant", "entrypoint": "sdk-cli", "message": {"content": "x".repeat(64 * 1024)}});
    let mut records = vec![ran("sdk-cli", "Start")];
    records.extend(std::iter::repeat_n(filler.clone(), 20));
    records.push(ran("cli", "In the middle"));
    records.extend(std::iter::repeat_n(filler, 70));
    let bytes = lines(&records);
    assert!(bytes.len() as u64 > HEAD_SCAN + TAIL_SCAN);
    assert!(
        read(&bytes).transcript.is_headless(),
        "the middle is not read"
    );
}

#[test]
fn titles_are_one_short_line() {
    assert_eq!(one_line("  a\tb\n\u{7}c  ", 200), "a b c");
    assert_eq!(one_line(&"字".repeat(300), 200).chars().count(), 200);
}
