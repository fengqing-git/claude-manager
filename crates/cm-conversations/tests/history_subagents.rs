//! What each subagent of a past session ran on: the cases of the guest's `test_subagents.py`.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use cm_chat_proto::ToolDetail;
use common::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const AGENT: &str = "ab130b84c66fb19d3";

fn record(kind: &str, uuid: &str, parent: Option<&str>, content: Value) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent,
        "message": {"role": kind, "content": content}})
}

fn reply(uuid: &str, model: &str, effort: Option<&str>) -> Value {
    let mut row = with(
        record("assistant", uuid, None, json!([text_block("ok")])),
        "isSidechain",
        json!(true),
    );
    row["message"]["model"] = json!(model);
    if let Some(effort) = effort {
        row["effort"] = json!(effort);
    }
    row
}

fn session(folder: &Path, tool: &str, result: Value) {
    let call = tool_use("toolu_1", tool, json!({"description": "look"}));
    let answer = tool_result("toolu_1", json!("Async agent launched"));
    write(
        folder,
        &[
            record("user", "u1", None, json!("go")),
            record("assistant", "a1", Some("u1"), json!([call])),
            with(
                record("user", "u2", Some("a1"), json!([answer])),
                "toolUseResult",
                result,
            ),
        ],
        b"",
    );
}

fn agent_file(folder: &Path, agent: &str) -> std::path::PathBuf {
    folder
        .join(KEY)
        .join("subagents")
        .join(format!("agent-{agent}.jsonl"))
}

fn write_agent(folder: &Path, agent: &str, rows: &[Value]) {
    let path = agent_file(folder, agent);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines(rows)).unwrap();
}

/// The model and effort the first call's subagent ran on.
fn run(folder: &Path) -> Option<(String, Option<String>)> {
    let read = read(folder);
    match calls(&read.items)[0].detail.clone()? {
        ToolDetail::Agent { model, effort } => Some((model, effort)),
        _ => None,
    }
}

#[test]
fn a_subagent_brings_what_its_latest_request_ran_on() {
    assert_eq!(
        run(&fixture("subagent_latest_run")),
        Some(("claude-opus-5-5".to_owned(), Some("xhigh".to_owned())))
    );
}

#[test]
fn an_effort_never_written_down_stays_unsaid() {
    assert_eq!(
        run(&fixture("subagent_no_effort")),
        Some(("claude-haiku-5-5".to_owned(), None))
    );
}

#[test]
fn nothing_is_said_without_a_file_that_names_a_model() {
    assert_eq!(run(&fixture("subagent_without_file")), None);
    assert_eq!(run(&fixture("subagent_without_model")), None);
}

#[test]
fn only_calls_that_start_a_subagent_are_looked_up() {
    assert_eq!(run(&fixture("subagent_of_another_tool")), None);
}

#[test]
fn long_and_odd_values_are_cut_and_cleaned() {
    let (model, effort) = run(&fixture("subagent_odd_values")).unwrap();
    assert_eq!(model, format!("claude-opus{}", "9".repeat(400))[..200]);
    assert_eq!(effort.unwrap(), format!("x high{}", "h".repeat(99))[..40]);
}

#[test]
fn refuses_an_agent_id_that_could_leave_the_folder() {
    let scratch = scratch();
    let folder = scratch.path();
    write_agent(folder, AGENT, &[reply("s1", "claude-opus-5-5", None)]);
    fs::write(
        folder.join("agent-x.jsonl"),
        lines(&[reply("s1", "m", None)]),
    )
    .unwrap();
    let long = "x".repeat(65);
    for bad in ["../x", "a/b", "", &long, ".", "a\n", "../../agent-x"] {
        session(folder, "Agent", json!({"agentId": bad}));
        assert_eq!(run(folder), None, "{bad:?}");
    }
    session(folder, "Agent", json!("Done"));
    assert_eq!(run(folder), None);
}

#[test]
fn refuses_links_on_the_way_to_the_file() {
    let scratch = scratch();
    let folder = scratch.path();
    session(folder, "Agent", json!({"agentId": AGENT}));
    let elsewhere = folder.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let target = elsewhere.join(format!("agent-{AGENT}.jsonl"));
    fs::write(&target, lines(&[reply("s1", "claude-opus-5-5", None)])).unwrap();
    fs::create_dir_all(folder.join(KEY)).unwrap();
    symlink(&elsewhere, folder.join(KEY).join("subagents")).unwrap();
    assert_eq!(run(folder), None);
    fs::remove_file(folder.join(KEY).join("subagents")).unwrap();
    fs::create_dir_all(folder.join(KEY).join("subagents")).unwrap();
    symlink(&target, agent_file(folder, AGENT)).unwrap();
    assert_eq!(run(folder), None);
    // The session's own folder as a link is refused too.
    fs::remove_dir_all(folder.join(KEY)).unwrap();
    fs::create_dir_all(elsewhere.join("subagents")).unwrap();
    fs::copy(
        &target,
        elsewhere
            .join("subagents")
            .join(format!("agent-{AGENT}.jsonl")),
    )
    .unwrap();
    symlink(&elsewhere, folder.join(KEY)).unwrap();
    assert_eq!(run(folder), None);
}

#[test]
fn a_long_file_is_read_from_its_end_only() {
    let scratch = scratch();
    let folder = scratch.path();
    session(folder, "Agent", json!({"agentId": AGENT}));
    let mut filler = reply("s0", "claude-sonnet-5-5", Some("low"));
    filler["message"]["content"] = json!([text_block(&"z".repeat(256 * 1024))]);
    let last = reply("s1", "claude-opus-5-5", Some("max"));
    write_agent(folder, AGENT, &[filler.clone(), last.clone()]);
    assert_eq!(
        run(folder),
        Some(("claude-opus-5-5".to_owned(), Some("max".to_owned())))
    );
    write_agent(folder, AGENT, &[last, filler]);
    assert_eq!(run(folder), None);
}

#[test]
fn stops_looking_after_its_limit_newest_first() {
    let scratch = scratch();
    let folder = scratch.path();
    let mut rows = vec![record("user", "u0", None, json!("go"))];
    let mut ids = Vec::new();
    for index in 0..202 {
        let agent = format!("a{index}");
        let parent = if index > 0 {
            format!("r{}", index - 1)
        } else {
            "u0".to_owned()
        };
        let call = tool_use(&format!("t{index}"), "Agent", json!({}));
        rows.push(record(
            "assistant",
            &format!("c{index}"),
            Some(&parent),
            json!([call]),
        ));
        let answer = tool_result(&format!("t{index}"), json!("ok"));
        rows.push(with(
            record(
                "user",
                &format!("r{index}"),
                Some(&format!("c{index}")),
                json!([answer]),
            ),
            "toolUseResult",
            json!({"agentId": agent}),
        ));
        write_agent(folder, &agent, &[reply("s", "claude-opus-5-5", None)]);
        ids.push(format!("t{index}"));
    }
    write(folder, &rows, b"");
    let read = read(folder);
    let named: Vec<String> = calls(&read.items)
        .into_iter()
        .filter(|call| call.detail.is_some())
        .map(|call| call.call.clone())
        .collect();
    assert_eq!(named, ids[2..]);
    // A page looks up its own calls: the oldest come with the page that holds them.
    let mut history = open(folder);
    let newest = history.page(None, Some(200)).unwrap();
    let oldest = history.page(newest.earlier.as_deref(), Some(200)).unwrap();
    assert!(
        calls(&oldest.items)
            .iter()
            .all(|call| call.detail.is_some())
    );
}
