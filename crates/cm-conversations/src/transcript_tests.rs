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

/// What Claude Code writes down for a slash command.
fn command(name: &str, typed: &str) -> serde_json::Value {
    user(&format!(
        "<command-message>{name}</command-message>\n<command-name>/{name}</command-name>\n\
         <command-args>{typed}</command-args>"
    ))
}

fn reply(text: &str) -> serde_json::Value {
    json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
}

fn title(scan: &TranscriptScan) -> Option<&str> {
    scan.transcript.prompt.as_ref()?.title.as_deref()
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
fn a_command_claude_answered_names_a_conversation_nobody_wrote_in() {
    let expanded = json!({"type": "user", "isMeta": true, "message": {"content": "Review it."}});
    let output = user("<local-command-stdout>Done</local-command-stdout>");
    let tool = json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": "t", "name": "Bash", "input": {}}
    ]}});
    let shell = [
        user("<bash-input>npm test</bash-input>"),
        user("<bash-stdout>1 failed</bash-stdout><bash-stderr></bash-stderr>"),
    ];
    let said = reply("Two things.");
    for (expected, records) in [
        (
            "/code-review",
            vec![command("code-review", ""), expanded, said.clone()],
        ),
        (
            "/code-review high the login",
            vec![command("code-review", "high the login"), tool],
        ),
        // Claude Code answers it first, and Claude goes on from there.
        (
            "/goal ship it",
            vec![command("goal", "ship it"), output.clone(), said.clone()],
        ),
        (
            "/tidy",
            vec![
                command("model", ""),
                output,
                command("tidy", ""),
                said.clone(),
            ],
        ),
        (
            "/plan",
            vec![
                command("plan", ""),
                said.clone(),
                command("tidy", ""),
                said.clone(),
            ],
        ),
        (
            "! npm test",
            shell.into_iter().chain([said.clone()]).collect(),
        ),
    ] {
        let scan = read(&lines(&records));
        assert!(scan.transcript.is_conversation(), "{expected}");
        assert_eq!(title(&scan), Some(expected));
    }

    let headless = [command("code-review", ""), said].map(|mut record| {
        record["entrypoint"] = "sdk-cli".into();
        record
    });
    let scan = read(&lines(&headless));
    assert!(scan.transcript.is_conversation() && scan.transcript.is_headless());
}

#[test]
fn a_command_claude_did_not_answer_makes_no_conversation() {
    let marked = |text: &str, field: &str| {
        let mut record = reply(text);
        record[field] = true.into();
        record
    };
    let mut placeholder = reply("No response requested.");
    placeholder["message"]["model"] = "<synthetic>".into();
    let thinking = json!({"type": "assistant", "message": {"content": [
        {"type": "thinking", "thinking": "plan"}
    ]}});
    let output = user("<local-command-stdout>Done</local-command-stdout>");
    for records in [
        vec![command("login", ""), output.clone()],
        vec![
            command("model", "opus"),
            output.clone(),
            command("status", ""),
        ],
        vec![command("clear", "")],
        vec![
            command("review", ""),
            marked("API Error: overloaded", "isApiErrorMessage"),
        ],
        vec![command("review", ""), placeholder],
        vec![command("review", ""), marked("Found it.", "isSidechain")],
        vec![
            command("review", ""),
            thinking,
            user("[Request interrupted by user]"),
        ],
        vec![reply("Nobody asked."), command("model", ""), output],
    ] {
        let scan = read(&lines(&records));
        assert!(!scan.transcript.is_conversation(), "{records:?}");
    }
}

#[test]
fn a_reply_to_a_task_or_another_conversation_is_none_to_the_command_before() {
    let from = |kind: &str| {
        let mut record = user("<task-notification>Done</task-notification>");
        record["origin"] = json!({"kind": kind});
        record
    };
    for kind in ["task-notification", "peer"] {
        let mut records = vec![command("clear", ""), from(kind), reply("The build passed.")];
        assert!(
            !read(&lines(&records)).transcript.is_conversation(),
            "{kind}"
        );
        records.extend([command("review", ""), reply("Two things.")]);
        assert_eq!(title(&read(&lines(&records))), Some("/review"), "{kind}");
        records.push(user("Fix the first"));
        assert_eq!(
            title(&read(&lines(&records))),
            Some("Fix the first"),
            "{kind}"
        );
    }
    // One answered before they came keeps its name.
    let records = [
        command("review", ""),
        reply("Two things."),
        from("peer"),
        reply("Hello."),
    ];
    assert_eq!(title(&read(&lines(&records))), Some("/review"));
}

#[test]
fn a_message_written_after_a_command_names_it() {
    for records in [
        vec![command("model", ""), user("Fix the login")],
        vec![
            command("review", ""),
            reply("Two things."),
            user("Fix the login"),
            command("tidy", ""),
            reply("Done."),
        ],
    ] {
        assert_eq!(title(&read(&lines(&records))), Some("Fix the login"));
    }
}

#[test]
fn a_command_names_it_once_the_reply_is_there() {
    let mut bytes = lines(&[command("review", "")]);
    let mut scan = read(&bytes);
    assert!(!scan.transcript.is_conversation());
    // The reply is still being written.
    let whole = reply("Two things.").to_string();
    let (start, rest) = whole.split_at(whole.len() - 5);
    bytes.extend_from_slice(start.as_bytes());
    grow(&mut scan, &bytes);
    assert!(!scan.transcript.is_conversation());
    bytes.extend_from_slice(rest.as_bytes());
    bytes.push(b'\n');
    grow(&mut scan, &bytes);
    assert_eq!(title(&scan), Some("/review"));
    assert_eq!(scan, read(&bytes), "the same as reading it whole");

    bytes.extend(lines(&[user("Fix the first")]));
    grow(&mut scan, &bytes);
    assert_eq!(title(&scan), Some("Fix the first"));
    assert_eq!(scan, read(&bytes), "the same as reading it whole");
}

/// A file that counts what is read of it.
struct Counted<'a> {
    file: Cursor<&'a [u8]>,
    read: u64,
}

impl<'a> Counted<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            file: Cursor::new(bytes),
            read: 0,
        }
    }
}

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(buffer)?;
        self.read += read as u64;
        Ok(read)
    }
}

impl Seek for Counted<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

#[test]
fn a_reply_past_the_head_is_found_without_reading_more_of_the_file() {
    // What came with the command fills the head.
    let picture = json!({"type": "attachment", "data": "x".repeat(64 * 1024)});
    let mut records = vec![command("review", "")];
    records.extend(std::iter::repeat_n(picture, 90));
    let mut bytes = lines(&records);
    let unanswered = bytes.len() as u64;
    assert!(unanswered > HEAD_SCAN + TAIL_SCAN);
    let mut scan = read(&bytes);
    assert!(!scan.transcript.is_conversation());

    bytes.extend(lines(&[reply("Two things.")]));
    let len = bytes.len() as u64;
    let mut file = Counted::new(&bytes);
    scan.grow(&mut file, len).unwrap();
    assert_eq!(title(&scan), Some("/review"));
    assert_eq!(file.read, len - unanswered, "only what was added");

    let mut file = Counted::new(&bytes);
    let whole = TranscriptScan::read(&mut file, len).unwrap();
    assert_eq!(title(&whole), Some("/review"));
    // The head ends with the record that reaches its limit.
    let head = HEAD_SCAN + 2 * 64 * 1024;
    assert!(file.read <= head + TAIL_SCAN, "{} bytes", file.read);
}

const WORDS: &str = r#"{"type":"text","text":"[Image #1] Why is this red?"}"#;

fn picture(length: usize) -> String {
    format!(
        r#"{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{}"}}}}"#,
        "A".repeat(length)
    )
}

/// A message as Claude Code writes it down: when and where come after what it holds.
fn shown(content: &str) -> String {
    let message = format!(r#"{{"role":"user","content":[{content}]}}"#);
    let at = r#""timestamp":"2026-11-17T08:00:00.000Z","cwd":"/Users/me/app""#;
    format!("{{\"type\":\"user\",\"message\":{message},{at}}}\n")
}

#[test]
fn a_first_message_with_large_pictures_names_it() {
    let (large, half) = (picture(1536 * 1024), picture(600 * 1024));
    let nothing: [serde_json::Value; 0] = [];
    let switched = [
        command("model", "opus"),
        user("<local-command-stdout>Set model</local-command-stdout>"),
    ];
    for (before, content) in [
        (&nothing[..], format!("{WORDS},{large}")),
        (&nothing[..], format!("{large},{WORDS}")),
        (&nothing[..], format!("{WORDS},{half},{half}")),
        (&switched[..], format!("{WORDS},{large}")),
    ] {
        let mut bytes = lines(before);
        bytes.extend_from_slice(shown(&content).as_bytes());
        bytes.extend(lines(&[reply("I see.")]));
        let scan = read(&bytes);
        assert_eq!(title(&scan), Some("Why is this red?"));
        assert_eq!(scan.transcript.cwd.as_deref(), Some("/Users/me/app"));
        assert!(scan.transcript.created_at.is_some());
    }
}

#[test]
fn a_large_picture_still_being_written_is_read_again_once_whole() {
    let whole = shown(&format!("{WORDS},{}", picture(1536 * 1024)));
    let (start, rest) = whole.split_at(whole.len() - 5);
    let mut bytes = start.as_bytes().to_vec();
    let mut scan = read(&bytes);
    assert!(!scan.transcript.is_conversation());
    bytes.extend_from_slice(rest.as_bytes());
    grow(&mut scan, &bytes);
    assert_eq!(title(&scan), Some("Why is this red?"));
    assert_eq!(scan, read(&bytes), "the same as reading it whole");
}

#[test]
fn a_record_too_long_to_read_whole_leaves_no_conversation_out() {
    let pictures = picture(17 * 1024 * 1024);
    let nothing: [serde_json::Value; 0] = [];
    let result = [r#"{"type":"tool_result","content":["#, &pictures, "]}"];
    let model = [command("model", "opus")];
    let answered = [command("review", ""), reply("Two things.")];
    for (before, content, expected) in [
        (
            &nothing[..],
            [WORDS, ",", &pictures],
            Some("Why is this red?"),
        ),
        (&nothing[..], [&pictures, ",", WORDS], None),
        (
            &model[..],
            [WORDS, ",", &pictures],
            Some("Why is this red?"),
        ),
        (&model[..], [&pictures, "", ""], None),
        (&nothing[..], result, None),
        (&model[..], result, None),
        (&answered[..], result, Some("/review")),
    ] {
        let mut bytes = lines(before);
        bytes.extend_from_slice(shown(&content.concat()).as_bytes());
        let mut said = reply("I see.");
        said["cwd"] = "/Users/me/app".into();
        bytes.extend(lines(&[said]));
        let mut file = Counted::new(&bytes);
        let scan = TranscriptScan::read(&mut file, bytes.len() as u64).unwrap();
        assert!(scan.transcript.is_conversation());
        assert_eq!(title(&scan), expected);
        assert_eq!(scan.transcript.cwd.as_deref(), Some("/Users/me/app"));
        let head = MAX_RECORD + 2 * 64 * 1024;
        assert!(file.read <= head + TAIL_SCAN, "{} bytes", file.read);
    }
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
