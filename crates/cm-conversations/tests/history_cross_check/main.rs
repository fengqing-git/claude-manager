//! The Rust reader against the guest's own `history.py` on the same transcripts, field by
//! field: every fixture, and longer ones made here. Needs `python3` (standard library only,
//! run with `-I`) and this repository's `apps/desktop/guest/claude-gui`; skipped without them.
#![cfg(unix)]
// The test starts Python itself; this crate has no process helpers to go through.
#![allow(clippy::disallowed_methods)]
#![allow(clippy::unwrap_used)]

#[path = "../common/mod.rs"]
mod common;
mod shape;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use pretty_assertions::assert_eq;
use proptest::strategy::{Strategy, ValueTree};
use proptest::test_runner::TestRunner;
use serde_json::{Value, json};
use shape::{check, check_items, listed, python_listed};

/// A message's uuid as the CLI writes it: history.py only reads the images of one so named.
const SEEN: &str = "b0000000-0000-4000-8000-000000000007";

fn guest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/guest/claude-gui")
}

fn has_python() -> bool {
    let found = Command::new("python3")
        .args(["-I", "-c", "import sys; sys.exit(sys.version_info[0] != 3)"])
        .output();
    found.is_ok_and(|output| output.status.success()) && guest().join("history.py").is_file()
}

/// history.py's answers for each folder.
fn python(folders: &[PathBuf]) -> Vec<Value> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/history_cross_check.py");
    let output = Command::new("python3")
        .arg("-I")
        .arg(script)
        .arg(guest())
        .args(folders)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice::<Vec<Value>>(&output.stdout).unwrap()
}

/// Transcripts too long to keep as fixtures, made the way the guest's tests make them.
fn made(root: &Path) -> Vec<PathBuf> {
    let folder = |name: &str| {
        let folder = root.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    };
    let long = folder("long_session");
    let records: Vec<Value> = (0..2005)
        .map(|index| {
            let parent = (index > 0).then(|| (index - 1).to_string());
            user(
                &index.to_string(),
                parent.as_deref(),
                json!(format!("m{index}")),
            )
        })
        .collect();
    write(&long, &records, b"");
    let medley = folder("medley");
    let word = "<task-notification><tool-use-id>t3</tool-use-id><status>completed</status>\
        <summary>done</summary><result>all good</result></task-notification>";
    write(
        &medley,
        &[
            user("u1", None, json!("start")),
            assistant_in(
                "a1",
                Some("u1"),
                json!([{"type": "thinking", "thinking": "plan"}]),
                "m1",
            ),
            assistant_in(
                "a2",
                Some("a1"),
                json!([
                    text_block("Two reads."),
                    tool_use("t1", "Read", json!({"file_path": "/x/a.rs"})),
                    tool_use("t2", "Grep", json!({"pattern": "fn"}))
                ]),
                "m1",
            ),
            user(
                "u2",
                Some("a2"),
                json!([
                    tool_result("t1", json!([text_block("one"), text_block("two")])),
                    tool_result("t2", json!("hits"))
                ]),
            ),
            assistant(
                "a3",
                Some("u2"),
                json!([tool_use(
                    "t3",
                    "Bash",
                    json!({"command": "make", "run_in_background": true})
                )]),
            ),
            user(
                "u3",
                Some("a3"),
                json!([tool_result("t3", json!("started"))]),
            ),
            user(
                "u4",
                Some("u3"),
                json!([text_block("[Request interrupted by user for tool use]")]),
            ),
            user("u5", Some("u4"), json!("abandoned")),
            assistant("a5", Some("u5"), json!([text_block("gone")])),
            with(
                user("u6", Some("u4"), json!(word)),
                "origin",
                json!({"kind": "task-notification"}),
            ),
            json!({"type": "system", "subtype": "compact_boundary", "uuid": "c", "parentUuid": null, "logicalParentUuid": "u6"}),
            with(
                user("s1", Some("c"), json!("summary of it all")),
                "isCompactSummary",
                json!(true),
            ),
            user(
                SEEN,
                Some("s1"),
                json!([text_block("look [Image #1]"), {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": PNG}}]),
            ),
            json!({"type": "ai-title", "aiTitle": "A medley"}),
            assistant(
                "a7",
                Some(SEEN),
                json!([
                    text_block("Seen."),
                    tool_use("t4", "Agent", json!({"description": "dig"}))
                ]),
            ),
            with(
                user(
                    "u8",
                    Some("a7"),
                    json!([tool_result("t4", json!("pointer"))]),
                ),
                "toolUseResult",
                json!({"handback": "send", "handbackReport": {"text": "found"}, "agentId": "deep1"}),
            ),
        ],
        b"",
    );
    let agents = medley.join(KEY).join("subagents");
    fs::create_dir_all(&agents).unwrap();
    let mut reply = assistant("s", None, json!([text_block("ok")]));
    reply["message"]["model"] = json!("claude-opus-5-5");
    reply["effort"] = json!("high");
    fs::write(agents.join("agent-deep1.jsonl"), lines(&[reply])).unwrap();
    vec![long, medley]
}

#[test]
fn reads_every_transcript_as_history_py_does() {
    if !has_python() {
        eprintln!("skipped: no python3, or no guest history.py");
        return;
    }
    let scratch = scratch();
    let mut folders: Vec<PathBuf> = fs::read_dir(fixture(""))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders.extend(made(scratch.path()));
    let answers = python(&folders);
    assert_eq!(answers.len(), folders.len());
    for (folder, answer) in folders.iter().zip(&answers) {
        check(folder, answer);
    }
}

#[test]
fn reads_records_of_any_shape_as_history_py_does() {
    if !has_python() {
        eprintln!("skipped: no python3, or no guest history.py");
        return;
    }
    let scratch = scratch();
    let mut runner = TestRunner::deterministic();
    let transcripts = common::strategies::transcript();
    let folders: Vec<PathBuf> = (0..300)
        .map(|case| {
            let folder = scratch.path().join(format!("case{case}"));
            fs::create_dir_all(&folder).unwrap();
            let records = transcripts.new_tree(&mut runner).unwrap().current();
            write(&folder, &records, b"");
            folder
        })
        .collect();
    let answers = python(&folders);
    let shown: usize = answers
        .iter()
        .map(|answer| answer["items"].as_array().map_or(0, Vec::len))
        .sum();
    eprintln!("{shown} items in {} transcripts", folders.len());
    assert!(shown > 500, "the records should show something");
    for (folder, answer) in folders.iter().zip(&answers) {
        check_items(folder, answer, true);
        assert_eq!(
            listed(folder),
            python_listed(answer),
            "{}",
            folder.display()
        );
    }
}
