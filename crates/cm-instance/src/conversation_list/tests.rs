use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use cm_conversations::PromptTitle;
use serde_json::json;

use super::*;

const FIRST: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
const SECOND: &str = "7a2e3d4c-5b6f-4071-9283-a4b5c6d7e8f9";
const THIRD: &str = "8b3f4e5d-6c70-4182-a394-b5c6d7e8f90a";

/// Runs the helper as Linux would, with `home` as the user's home folder.
fn helper(home: &Path, known: &[KnownTranscript], config: Option<&Path>) -> TranscriptListing {
    let mut command = Command::new("python3");
    command
        .arg("-I")
        .arg("-c")
        .arg(SCRIPT)
        .env("HOME", home)
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(config) = config {
        command.env("CLAUDE_CONFIG_DIR", config);
    }
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(known_input(known).as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    parse(&output.stdout)
}

fn write(path: &Path, records: &[serde_json::Value], mtime_seconds: i64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = records.iter().map(|record| format!("{record}\n")).collect();
    fs::write(path, text).unwrap();
    let time = std::time::UNIX_EPOCH + Duration::from_secs(mtime_seconds.unsigned_abs());
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn user(cwd: &str, text: &str) -> serde_json::Value {
    json!({
        "type": "user",
        "cwd": cwd,
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": text}
    })
}

fn file_of(listed: &ListedTranscript) -> &TranscriptFile {
    match listed {
        ListedTranscript::Read { file, .. } | ListedTranscript::Unread { file } => file,
        ListedTranscript::Same { session } => panic!("{session} was only named"),
    }
}

#[test]
fn lists_newest_first_and_reads_only_what_changed() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let projects = home.join(".claude/projects");
    write(
        &projects.join(format!("-home-zoe-app/{FIRST}.jsonl")),
        &[
            user(
                "/home/zoe/app",
                "<pasted_content id=\"1\">\nlog\n</pasted_content>\nFix the login",
            ),
            json!({"type": "ai-title", "aiTitle": "Login fix"}),
        ],
        1_000,
    );
    write(
        &projects.join(format!("-home-zoe-site/{}.jsonl", SECOND.to_uppercase())),
        &[
            user("/home/zoe/site", "Newer"),
            json!({"type": "custom-title", "customTitle": "Mine"}),
        ],
        2_000,
    );
    // Not conversations of the list: a link, a subagent's record, another name.
    std::os::unix::fs::symlink(
        "/etc/hostname",
        projects.join(format!("-home-zoe-app/{THIRD}.jsonl")),
    )
    .unwrap();
    write(
        &projects.join(format!("-home-zoe-app/{FIRST}/subagents/agent-1.jsonl")),
        &[user("/x", "sub")],
        3_000,
    );
    write(&projects.join("-home-zoe-app/notes.jsonl"), &[], 3_000);

    let listing = helper(home, &[], None);
    assert!(!listing.is_partial);
    assert_eq!(listing.transcripts.len(), 2);
    let ListedTranscript::Read { file, transcript } = &listing.transcripts[0] else {
        panic!("not read: {:?}", listing.transcripts[0]);
    };
    assert_eq!(file.session, SECOND, "in lower case");
    assert_eq!(file.project, "-home-zoe-site");
    assert_eq!(file.mtime_ms, 2_000_000);
    assert_eq!(transcript.titles.best(), (Some("Mine"), true));
    let ListedTranscript::Read { transcript, .. } = &listing.transcripts[1] else {
        panic!("not read");
    };
    assert_eq!(transcript.cwd.as_deref(), Some("/home/zoe/app"));
    assert_eq!(
        transcript.created_at.as_deref(),
        Some("2026-11-17T08:00:00.000Z")
    );
    assert_eq!(
        transcript.prompt,
        Some(PromptTitle {
            title: Some("Fix the login".into()),
            is_paste_only: false
        })
    );
    assert_eq!(transcript.titles.best(), (Some("Login fix"), false));

    let known: Vec<KnownTranscript> = listing
        .transcripts
        .iter()
        .map(|listed| KnownTranscript {
            session: file_of(listed).session.clone(),
            mtime_ms: file_of(listed).mtime_ms,
            size: file_of(listed).size,
        })
        .collect();
    let again = helper(home, &known[..1], None);
    assert_eq!(
        again.transcripts[0],
        ListedTranscript::Same {
            session: SECOND.into()
        }
    );
    assert!(matches!(
        again.transcripts[1],
        ListedTranscript::Read { .. }
    ));
}

#[test]
fn a_command_claude_answered_names_a_conversation_nobody_wrote_in() {
    const FOURTH: &str = "9c405f6e-7d81-4293-b4a5-c6d7e8f90a1b";
    const FIFTH: &str = "ad516f7f-8e92-43a4-85b6-d7e8f90a1b2c";
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let command = |name: &str, typed: &str| {
        user(
            "/w",
            &format!(
                "<command-message>{name}</command-message>\n<command-name>/{name}</command-name>\n\
                 <command-args>{typed}</command-args>"
            ),
        )
    };
    let output = user("/w", "<local-command-stdout>Done</local-command-stdout>");
    let reply =
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Done."}]}});
    let mut error = reply.clone();
    error["isApiErrorMessage"] = true.into();
    let mut told = user("/w", "<task-notification>Done</task-notification>");
    told["origin"] = json!({"kind": "task-notification"});
    // What came with the command fills the head.
    let picture = json!({"type": "attachment", "data": "x".repeat(1024 * 1024)});
    for (session, mtime_seconds, records) in [
        (
            FIRST,
            4_000,
            vec![
                command("model", ""),
                output.clone(),
                command("review", "the login"),
                reply.clone(),
            ],
        ),
        (
            SECOND,
            3_000,
            vec![command("tidy", ""), picture, reply.clone()],
        ),
        (THIRD, 2_000, vec![command("login", ""), output, error]),
        (
            FOURTH,
            1_000,
            vec![
                command("review", ""),
                reply.clone(),
                user("/w", "Fix the first"),
            ],
        ),
        // Claude answered what a background task said, not the command.
        (FIFTH, 500, vec![command("clear", ""), told, reply]),
    ] {
        let path = home.join(format!(".claude/projects/-w/{session}.jsonl"));
        write(&path, &records, mtime_seconds);
    }
    let listing = helper(home, &[], None);
    let titles: Vec<Option<&str>> = listing
        .transcripts
        .iter()
        .map(|listed| match listed {
            ListedTranscript::Read { transcript, .. } => {
                assert_eq!(transcript.is_conversation(), transcript.prompt.is_some());
                transcript.prompt.as_ref()?.title.as_deref()
            }
            other => panic!("not read: {other:?}"),
        })
        .collect();
    assert_eq!(
        titles,
        [
            Some("/review the login"),
            Some("/tidy"),
            None,
            Some("Fix the first"),
            None
        ]
    );
}

/// Writes `lines` as they are, for records `serde_json` would not make.
fn write_raw(path: &Path, lines: &[String], mtime_seconds: i64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines.concat()).unwrap();
    let time = std::time::UNIX_EPOCH + Duration::from_secs(mtime_seconds.unsigned_abs());
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn a_line_nested_too_deep_is_skipped_and_the_listing_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let projects = home.join(".claude/projects");
    let deep = format!("{}{}\n", "[".repeat(200_000), "]".repeat(200_000));
    let deep_title = format!(
        "{{\"type\":\"ai-title\",\"aiTitle\":\"Deep\",\"x\":{}{}}}\n",
        "[".repeat(200_000),
        "]".repeat(200_000)
    );
    write_raw(
        &projects.join(format!("-w/{FIRST}.jsonl")),
        &[
            deep.clone(),
            format!("{}\n", user("/w", "After the deep line")),
            format!("{}\n", json!({"type": "ai-title", "aiTitle": "Kept"})),
            deep_title,
        ],
        2_000,
    );
    write_raw(&projects.join(format!("-w/{THIRD}.jsonl")), &[deep], 3_000);
    write(
        &projects.join(format!("-w/{SECOND}.jsonl")),
        &[user("/w", "Another")],
        1_000,
    );
    // JSON can name a lone surrogate, which is no text the app can read.
    write_raw(
        &projects.join(format!(
            "-v/{}.jsonl",
            "9c405f6e-7d81-4293-b4a5-c6d7e8f90a1b"
        )),
        &[
            "{\"type\":\"user\",\"cwd\":\"/v\",\"message\":{\"content\":\"Odd \\ud800 one\"}}\n"
                .to_owned(),
        ],
        500,
    );

    let listing = helper(home, &[], None);
    assert!(!listing.is_partial);
    let read: Vec<(&str, &Transcript)> = listing
        .transcripts
        .iter()
        .map(|listed| match listed {
            ListedTranscript::Read { file, transcript } => (file.session.as_str(), transcript),
            other => panic!("not read: {other:?}"),
        })
        .collect();
    assert_eq!(read.len(), 4, "{read:?}");
    assert_eq!(read[0].0, THIRD);
    assert!(!read[0].1.is_conversation(), "nothing in it is a record");
    assert_eq!(read[1].0, FIRST);
    assert_eq!(
        read[1]
            .1
            .prompt
            .as_ref()
            .and_then(|prompt| prompt.title.as_deref()),
        Some("After the deep line")
    );
    assert_eq!(read[1].1.titles.best(), (Some("Kept"), false));
    assert_eq!(read[2].0, SECOND);
    assert_eq!(
        read[3]
            .1
            .prompt
            .as_ref()
            .and_then(|prompt| prompt.title.as_deref()),
        Some("Odd ? one")
    );
}

#[test]
fn a_conversation_that_begins_with_large_pictures_is_listed() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let picture = |length: usize| {
        let data = "A".repeat(length);
        format!(r#"{{"type":"image","source":{{"type":"base64","data":"{data}"}}}}"#)
    };
    // As Claude Code writes a message down: where comes after what it holds.
    let message = |content: &str| {
        let message = format!(r#"{{"role":"user","content":[{content}]}}"#);
        format!("{{\"type\":\"user\",\"message\":{message},\"cwd\":\"/w\"}}\n")
    };
    let words = r#"{"type":"text","text":"[Image #1] Why is this red?"}"#;
    let command = user("/w", "<command-name>/model</command-name>");
    let model = format!("{command}\n");
    let reply = json!({"type": "assistant", "cwd": "/w",
        "message": {"content": [{"type": "text", "text": "I see."}]}});
    let reply = format!("{reply}\n");
    let (large, too_large) = (picture(1536 * 1024), picture(17 * 1024 * 1024));
    for (session, mtime_seconds, before, content) in [
        (FIRST, 3_000, &model[..], format!("{words},{large}")),
        (SECOND, 2_000, "", format!("{words},{too_large}")),
        (THIRD, 1_000, &model[..], too_large.clone()),
    ] {
        write_raw(
            &home.join(format!(".claude/projects/-w/{session}.jsonl")),
            &[before.to_owned(), message(&content), reply.clone()],
            mtime_seconds,
        );
    }
    let listing = helper(home, &[], None);
    let titles: Vec<Option<&str>> = listing
        .transcripts
        .iter()
        .map(|listed| match listed {
            ListedTranscript::Read { transcript, .. } => {
                assert!(transcript.is_conversation());
                assert_eq!(transcript.cwd.as_deref(), Some("/w"));
                transcript.prompt.as_ref()?.title.as_deref()
            }
            other => panic!("not read: {other:?}"),
        })
        .collect();
    let words = Some("Why is this red?");
    assert_eq!(titles, [words, words, None]);
}

/// A record of a conversation that ran by `entrypoint`.
fn ran(entrypoint: &str, cwd: &str, text: &str) -> serde_json::Value {
    let mut record = user(cwd, text);
    record["entrypoint"] = entrypoint.into();
    record
}

#[test]
fn a_conversation_that_only_ran_headless_says_so() {
    const FOURTH: &str = "9c405f6e-7d81-4293-b4a5-c6d7e8f90a1b";
    const FIFTH: &str = "ad516f7f-8e92-43a4-85b6-d7e8f90a1b2c";
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let projects = home.join(".claude/projects");
    let said = r#"{"type":"user","entrypoint":"cli"} or "entrypoint": "cli""#;
    let reply = |entrypoint: &str| json!({"type": "assistant", "entrypoint": entrypoint, "message": {"content": said}});
    write(
        &projects.join(format!("-w/{FIRST}.jsonl")),
        &[
            ran("sdk-cli", "/w", "Review the diff"),
            ran("sdk-cli", "/w", said),
            reply("sdk-cli"),
        ],
        5_000,
    );
    write(
        &projects.join(format!("-w/{SECOND}.jsonl")),
        &[ran("cli", "/w", "By hand"), reply("cli")],
        4_000,
    );
    // Taken up at a terminal after it ran headless.
    write(
        &projects.join(format!("-w/{THIRD}.jsonl")),
        &[
            ran("sdk-cli", "/w", "Start"),
            reply("sdk-cli"),
            ran("cli", "/w", "Go on"),
        ],
        3_000,
    );
    write(
        &projects.join(format!("-w/{FOURTH}.jsonl")),
        &[ran("claude-desktop", "/w", "From the desktop app")],
        2_000,
    );
    write(
        &projects.join(format!("-w/{FIFTH}.jsonl")),
        &[user("/w", "Before entrypoints")],
        1_000,
    );

    let listing = helper(home, &[], None);
    let flags: Vec<(&str, bool)> = listing
        .transcripts
        .iter()
        .map(|listed| match listed {
            ListedTranscript::Read { file, transcript } => {
                (file.session.as_str(), transcript.is_headless())
            }
            other => panic!("not read: {other:?}"),
        })
        .collect();
    assert_eq!(
        flags,
        [
            (FIRST, true),
            (SECOND, false),
            (THIRD, false),
            (FOURTH, false),
            (FIFTH, false)
        ]
    );
}

#[test]
fn follows_claude_config_dir() {
    let folder = tempfile::tempdir().unwrap();
    let config = folder.path().join("elsewhere");
    write(
        &config.join(format!("projects/-w/{FIRST}.jsonl")),
        &[user("/w", "Hi")],
        1_000,
    );
    let listing = helper(folder.path(), &[], Some(&config));
    assert_eq!(listing.transcripts.len(), 1);
    let empty = helper(folder.path(), &[], None);
    assert_eq!(empty, TranscriptListing::default(), "no projects folder");
}

#[test]
fn what_linux_says_is_checked() {
    let long = "x".repeat(MAX_CWD + 1);
    let stdout = [
        json!({"session": "../../etc/passwd", "project": "-a", "mtime": 1, "size": 1}),
        json!({"session": FIRST, "project": "a/b", "mtime": 1, "size": 1}),
        json!({"session": FIRST, "project": "-a", "mtime": 1, "size": 1, "cwd": long,
            "prompt": "Hi", "customTitle": " \u{7} ", "aiTitle": "Two\nlines", "createdAt": ""}),
        json!({"session": SECOND, "project": "-a", "mtime": 1, "size": 1, "unread": true}),
        json!({"session": THIRD.to_uppercase()}),
        json!({"session": SECOND, "project": "-a", "mtime": 1, "size": 1, "prompt": "Job",
            "headless": true}),
        json!({"session": FIRST, "project": "-a", "mtime": 1, "size": 1, "command": "no command"}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>();
    let cut = parse(stdout.as_bytes());
    assert!(cut.is_partial, "an answer without its last line was cut");
    assert_eq!(cut.transcripts.len(), 5);
    let ListedTranscript::Read { transcript, .. } = &cut.transcripts[0] else {
        panic!("not read");
    };
    assert_eq!(transcript.cwd, None);
    assert_eq!(transcript.created_at, None);
    assert_eq!(transcript.titles.custom, None);
    assert_eq!(transcript.titles.ai.as_deref(), Some("Two lines"));
    assert!(!transcript.is_headless());
    assert!(matches!(
        cut.transcripts[1],
        ListedTranscript::Unread { .. }
    ));
    assert_eq!(
        cut.transcripts[2],
        ListedTranscript::Same {
            session: THIRD.into()
        }
    );
    let ListedTranscript::Read { transcript, .. } = &cut.transcripts[3] else {
        panic!("not read");
    };
    assert!(transcript.is_headless());
    let ListedTranscript::Read { transcript, .. } = &cut.transcripts[4] else {
        panic!("not read");
    };
    assert!(!transcript.is_conversation());
    let whole = format!("{stdout}{}\n", json!({"done": true, "partial": false}));
    assert!(!parse(whole.as_bytes()).is_partial);
}

#[test]
fn only_session_ids_are_sent() {
    let known = [
        KnownTranscript {
            session: FIRST.into(),
            mtime_ms: 5,
            size: 9,
        },
        KnownTranscript {
            session: "x\ny 1 2".into(),
            mtime_ms: 1,
            size: 1,
        },
    ];
    assert_eq!(known_input(&known), format!("{FIRST} 5 9\n"));
}
