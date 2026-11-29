use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::*;

const MAIN: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
const FORK: &str = "7a2e3d4c-5b6f-4071-9283-a4b5c6d7e8f9";
const OTHER: &str = "8b3f4e5d-6c70-4182-a394-b5c6d7e8f90a";
const PROJECT: &str = "-Users-me-Desktop-demo";
/// 2026-11-17, in seconds.
const RECENT: i64 = 1_794_960_000;

/// Runs the helper as Linux would, with `home` as the user's home folder.
fn helper(home: &Path, jobs: &[&str], since_ms: i64) -> DelegationSearch {
    let jobs: Vec<String> = jobs.iter().map(|job| (*job).to_owned()).collect();
    let asked = asked_jobs(&jobs);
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
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input(&asked, since_ms).as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    parse(&output.stdout, &asked)
}

fn write(path: &Path, records: &[Value], mtime_seconds: i64) {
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

fn prompt(session: &str, at: &str) -> Value {
    json!({"type": "user", "sessionId": session, "timestamp": at,
        "message": {"role": "user", "content": "hand it to Demo1"}})
}

fn call(session: &str, id: &str, tool: &str, at: &str) -> Value {
    json!({"type": "assistant", "sessionId": session, "timestamp": at,
    "message": {"role": "assistant", "content": [
        {"type": "text", "text": "Handing it over."},
        {"type": "tool_use", "id": id, "name": tool, "input": {"account": "Demo1", "task": "x"}}
    ]}})
}

fn answer(session: &str, id: &str, content: Value, at: &str) -> Value {
    json!({"type": "user", "sessionId": session, "timestamp": at,
    "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": id, "content": content}
    ]}})
}

fn text(body: &str) -> Value {
    json!([{"type": "text", "text": body}])
}

fn main_transcript(home: &Path, session: &str) -> std::path::PathBuf {
    home.join(".claude/projects")
        .join(PROJECT)
        .join(format!("{session}.jsonl"))
}

fn found(search: &DelegationSearch) -> Vec<(&str, &str, bool)> {
    search
        .found
        .iter()
        .map(|found| {
            (
                found.job.as_str(),
                found.session.as_str(),
                found.is_ambiguous,
            )
        })
        .collect()
}

#[test]
fn finds_a_delegation_from_the_main_thread_and_from_a_subagent() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    write(
        &main_transcript(home, MAIN),
        &[
            prompt(MAIN, "2026-11-17T08:00:00.000Z"),
            call(
                MAIN,
                "toolu_main",
                "mcp__team__delegate",
                "2026-11-17T08:00:01.000Z",
            ),
            answer(
                MAIN,
                "toolu_main",
                text(r#"{"job":"t1a2b","branch":"cm/demo1/t1a2b","state":"starting"}"#),
                "2026-11-17T08:00:02.000Z",
            ),
        ],
        RECENT,
    );
    // A subagent's call and answer are only in its own transcript, under its session's folder.
    let agent = home
        .join(".claude/projects")
        .join(PROJECT)
        .join(OTHER)
        .join("subagents/agent-a629b20a0701895e1.jsonl");
    write(
        &agent,
        &[
            call(
                OTHER,
                "toolu_sub",
                "mcp__team__delegate",
                "2026-11-17T09:00:01.000Z",
            ),
            answer(
                OTHER,
                "toolu_sub",
                text(r#"{"job":"tz9y8","state":"starting"}"#),
                "2026-11-17T09:00:02.000Z",
            ),
        ],
        RECENT + 60,
    );
    write(
        &main_transcript(home, OTHER),
        &[prompt(OTHER, "2026-11-17T09:00:00.000Z")],
        RECENT + 60,
    );

    let search = helper(home, &["t1a2b", "tz9y8", "tnone"], 0);
    assert!(!search.is_partial);
    let mut rows = found(&search);
    rows.sort_unstable();
    assert_eq!(rows, [("t1a2b", MAIN, false), ("tz9y8", OTHER, false)]);
}

#[test]
fn a_delegation_from_claude_desktop_goes_by_its_plugin_name() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    write(
        &main_transcript(home, MAIN),
        &[
            prompt(MAIN, "2026-11-25T08:00:00.000Z"),
            call(
                MAIN,
                "toolu_desktop",
                "mcp__plugin_cm-desktop_team__delegate",
                "2026-11-25T08:00:01.000Z",
            ),
            answer(
                MAIN,
                "toolu_desktop",
                text(r#"{"job":"t1a2b","state":"queued"}"#),
                "2026-11-25T08:00:02.000Z",
            ),
            // Another plugin's tool of the same name hands out nothing.
            call(
                MAIN,
                "toolu_other",
                "mcp__plugin_other_team__delegate",
                "2026-11-25T08:00:03.000Z",
            ),
            answer(
                MAIN,
                "toolu_other",
                text(r#"{"job":"tz9y8","state":"queued"}"#),
                "2026-11-25T08:00:04.000Z",
            ),
        ],
        RECENT,
    );
    write(
        &main_transcript(home, OTHER),
        &[
            call(
                OTHER,
                "toolu_cli",
                "mcp__team__delegate",
                "2026-11-25T09:00:01.000Z",
            ),
            answer(
                OTHER,
                "toolu_cli",
                text(r#"{"job":"tq7r6","state":"queued"}"#),
                "2026-11-25T09:00:02.000Z",
            ),
        ],
        RECENT + 60,
    );
    let search = helper(home, &["t1a2b", "tz9y8", "tq7r6"], 0);
    let mut rows: Vec<(&str, &str, bool)> = search
        .found
        .iter()
        .map(|found| (found.job.as_str(), found.session.as_str(), found.is_desktop))
        .collect();
    rows.sort_unstable();
    assert_eq!(rows, [("t1a2b", MAIN, true), ("tq7r6", OTHER, false)]);
}

#[test]
fn reads_the_answer_with_words_around_it_or_as_mcp_content() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    write(
        &main_transcript(home, MAIN),
        &[
            call(
                MAIN,
                "toolu_1",
                "mcp__team__delegate",
                "2026-11-17T08:00:01.000Z",
            ),
            answer(
                MAIN,
                "toolu_1",
                json!(
                    r#"Started. {"job":"tw0rd","branch":"cm/demo1/tw0rd"} Notes follow {not json}."#
                ),
                "2026-11-17T08:00:02.000Z",
            ),
            call(
                MAIN,
                "toolu_2",
                "mcp__team__delegate",
                "2026-11-17T08:00:03.000Z",
            ),
            // The MCP content itself, as text.
            answer(
                MAIN,
                "toolu_2",
                json!(r#"[{"type":"text","text":"{\"job\":\"tmcp1\"}"}]"#),
                "2026-11-17T08:00:04.000Z",
            ),
        ],
        RECENT,
    );
    let search = helper(home, &["tw0rd", "tmcp1"], 0);
    let mut rows = found(&search);
    rows.sort_unstable();
    assert_eq!(rows, [("tmcp1", MAIN, false), ("tw0rd", MAIN, false)]);
}

#[test]
fn only_a_delegate_answer_counts() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    write(
        &main_transcript(home, MAIN),
        &[
            // `wait` names the task too, and so does a delegate call that was refused.
            call(
                MAIN,
                "toolu_wait",
                "mcp__team__wait",
                "2026-11-17T08:00:01.000Z",
            ),
            answer(
                MAIN,
                "toolu_wait",
                text(r#"{"jobs":[{"job":"t1a2b","state":"done"}],"job":"t1a2b"}"#),
                "2026-11-17T08:00:02.000Z",
            ),
            call(
                MAIN,
                "toolu_bad",
                "mcp__team__delegate",
                "2026-11-17T08:00:03.000Z",
            ),
            answer(
                MAIN,
                "toolu_bad",
                text(r#"{"error":"Demo1 is working on t1a2b"}"#),
                "2026-11-17T08:00:04.000Z",
            ),
        ],
        RECENT,
    );
    let search = helper(home, &["t1a2b"], 0);
    assert!(search.found.is_empty(), "{search:?}");
}

#[test]
fn a_fork_copy_gives_way_to_the_original() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    // Claude Code queues the prompt before it writes it: the original starts with that line,
    // which a fork does not copy (Claude Code 2.1.327).
    let queued = json!({"type": "queue-operation", "sessionId": MAIN,
        "timestamp": "2026-11-17T07:59:59.990Z", "operation": "enqueue"});
    let original = [
        prompt(MAIN, "2026-11-17T08:00:00.000Z"),
        call(
            MAIN,
            "toolu_main",
            "mcp__team__delegate",
            "2026-11-17T08:00:01.000Z",
        ),
        answer(
            MAIN,
            "toolu_main",
            text(r#"{"job":"t1a2b"}"#),
            "2026-11-17T08:00:02.000Z",
        ),
    ];
    let mut lines = vec![queued];
    lines.extend(original.iter().cloned());
    write(&main_transcript(home, MAIN), &lines, RECENT);
    // The fork is newer and is read first: its own queued prompt, then the copied lines with
    // their timestamps and its own session id. Its session id sorts before the original's.
    let fork = "0a1b2c3d-4e5f-4061-8273-94a5b6c7d8e9";
    let mut copied = vec![json!({"type": "queue-operation", "sessionId": fork,
        "timestamp": "2026-11-17T08:30:00.000Z", "operation": "enqueue"})];
    copied.extend(original.iter().map(|line| {
        let mut line = line.clone();
        line["sessionId"] = json!(fork);
        line
    }));
    write(&main_transcript(home, fork), &copied, RECENT + 600);
    write(
        &main_transcript(home, FORK),
        &[prompt(FORK, "2026-11-17T08:40:00.000Z")],
        RECENT + 700,
    );

    assert_eq!(found(&helper(home, &["t1a2b"], 0)), [("t1a2b", MAIN, true)]);
}

#[test]
fn reads_only_transcripts_changed_since_and_follows_no_link() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    let lines = |session: &str, job: &str| {
        vec![
            call(
                session,
                "toolu_x",
                "mcp__team__delegate",
                "2026-11-17T08:00:01.000Z",
            ),
            answer(
                session,
                "toolu_x",
                text(&format!(r#"{{"job":"{job}"}}"#)),
                "2026-11-17T08:00:02.000Z",
            ),
        ]
    };
    write(
        &main_transcript(home, MAIN),
        &lines(MAIN, "t0ld1"),
        RECENT - 86_400,
    );
    write(
        &main_transcript(home, OTHER),
        &lines(OTHER, "tnew1"),
        RECENT,
    );
    // A transcript that is a link elsewhere is not read.
    let outside = home.join("elsewhere.jsonl");
    write(&outside, &lines(FORK, "tlnk1"), RECENT);
    std::os::unix::fs::symlink(&outside, main_transcript(home, FORK)).unwrap();

    let since_ms = (RECENT - 3_600) * 1000;
    let search = helper(home, &["t0ld1", "tnew1", "tlnk1"], since_ms);
    assert_eq!(found(&search), [("tnew1", OTHER, false)]);
    let everything = helper(home, &["t0ld1", "tnew1", "tlnk1"], 0);
    let mut rows = found(&everything);
    rows.sort_unstable();
    assert_eq!(rows, [("t0ld1", MAIN, false), ("tnew1", OTHER, false)]);
}

#[test]
fn asks_only_about_valid_task_ids() {
    let jobs: Vec<String> = [
        "t1a2b", "T1A2B", "t1a2b", "x1a2b", "t1a2", "t1a2b3", "t1-2b", "tz9y8",
    ]
    .iter()
    .map(|job| (*job).to_owned())
    .collect();
    assert_eq!(asked_jobs(&jobs), ["t1a2b", "tz9y8"]);
    assert_eq!(input(&asked_jobs(&jobs), 42), "42\nt1a2b\ntz9y8\n");
    let many: Vec<String> = (0..100).map(|n| format!("t{n:04}")).collect();
    assert_eq!(asked_jobs(&many).len(), MAX_DELEGATION_JOBS);
    // Nothing valid: the helper is asked about nothing and answers nothing.
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(
        helper(folder.path(), &["bad;rm -rf"], 0),
        DelegationSearch::default_done()
    );
}

#[test]
fn keeps_only_answers_for_asked_tasks_with_session_ids() {
    let asked = vec!["t1a2b".to_owned()];
    let stdout = format!(
        "{}\n{}\n{}\n{}\n{}\n",
        json!({"job": "t1a2b", "session": MAIN.to_uppercase()}),
        json!({"job": "tzzzz", "session": MAIN}),
        json!({"job": "t1a2b", "session": "../../etc"}),
        json!({"job": "t1a2b", "session": MAIN, "ambiguous": true}),
        json!({"job": "t1a2b", "session": OTHER}),
    );
    let search = parse(stdout.as_bytes(), &asked);
    assert!(search.is_partial, "no last line: cut");
    assert_eq!(found(&search), [("t1a2b", MAIN, true)]);
    assert!(!search.found[0].is_desktop);
    let desktop = parse(
        format!(
            "{}\n",
            json!({"job": "t1a2b", "session": MAIN, "desktop": true})
        )
        .as_bytes(),
        &asked,
    );
    assert!(desktop.found[0].is_desktop);
    let done = parse(br#"{"done":true,"partial":false}"#, &asked);
    assert_eq!(done, DelegationSearch::default_done());
}

impl DelegationSearch {
    fn default_done() -> Self {
        Self {
            found: Vec::new(),
            is_partial: false,
        }
    }
}
