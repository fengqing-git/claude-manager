//! The two readers' answers in one shape, and the comparisons between them.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use cm_chat_proto::{ChatItem, ItemBody, TaskEnd, ToolDetail, ToolState};
use cm_conversations::Rules;
use cm_conversations::history::{History, ListSource, list};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::common::{open, read};

fn state_word(status: &str) -> &'static str {
    match status {
        "failed" => "failed",
        "killed" | "stopped" => "stopped",
        _ => "done",
    }
}

/// history.py's items, with a task's status in the words the contract keeps, and Claude's
/// finished move into or out of a worktree as the row the desktop shows for it. How large a
/// message's images are only it says.
fn python_items(answer: &Value) -> Vec<Value> {
    let mut items = answer["items"].as_array().cloned().unwrap();
    for item in &mut items {
        if let Some(item) = item.as_object_mut() {
            item.remove("sizes");
        }
        if let Some(status) = item["ended"]["status"].as_str() {
            item["ended"] =
                json!({"state": state_word(status), "summary": item["ended"]["summary"]});
        }
        let is_move = matches!(
            item["name"].as_str(),
            Some("EnterWorktree" | "ExitWorktree")
        );
        if is_move && item["isOpen"].is_null() && item["isError"] == json!(false) {
            *item = json!({"k": "worktree"});
        }
    }
    items
}

/// The Rust reader's items in history.py's shape, and whether it left any out.
fn rust_items(items: &[ChatItem], earlier: bool) -> (Vec<Value>, bool) {
    let mut ended = HashMap::new();
    for item in items {
        if let ItemBody::TaskResult {
            task,
            state,
            summary,
            ..
        } = &item.body
        {
            let state = match state {
                TaskEnd::Failed => "failed",
                TaskEnd::Stopped => "stopped",
                _ => "done",
            };
            ended.insert(task.clone(), json!({"state": state, "summary": summary}));
        }
    }
    let mut is_partial = earlier;
    let mut shaped = Vec::new();
    for item in items {
        let value = match &item.body {
            ItemBody::User {
                text,
                text_total,
                images,
                ..
            } => {
                assert_eq!(*text_total, None, "fixtures keep messages short");
                let mut value = json!({"k": "user", "text": text, "images": images.len()});
                if let Some(uuid) = item.id.strip_prefix("u-") {
                    value["ref"] = json!(uuid);
                }
                value
            }
            ItemBody::Assistant { text, .. } => json!({"k": "text", "text": text}),
            ItemBody::Thinking { text, .. } => json!({"k": "thinking", "text": text}),
            ItemBody::Notice { code, .. } if code == "turn_stopped" => json!({"k": "stopped"}),
            ItemBody::Notice { code, .. } if code == "history_partial" => {
                is_partial = true;
                continue;
            }
            ItemBody::Tool(call) => {
                let mut value = json!({"k": "tool", "id": call.call, "name": call.name,
                    "input": call.input.clone().unwrap_or(Value::Null)});
                if call.state == ToolState::Stopped {
                    value["isOpen"] = json!(true);
                    if let Some(output) = &call.output {
                        value["output"] = json!(output);
                    }
                } else {
                    value["isError"] = json!(call.state == ToolState::Error);
                    value["output"] = json!(call.output.clone().unwrap_or_default());
                }
                if let Some(word) = ended.get(&call.call) {
                    value["ended"] = word.clone();
                }
                if let Some(ToolDetail::Agent { model, effort }) = &call.detail {
                    value["agentModel"] = json!(model);
                    if let Some(effort) = effort {
                        value["agentEffort"] = json!(effort);
                    }
                }
                value
            }
            ItemBody::TaskResult { .. } => continue,
            ItemBody::Worktree { .. } => json!({"k": "worktree"}),
            other => panic!("history.py has no item like {other:?}"),
        };
        shaped.push(value);
    }
    (shaped, is_partial)
}

/// Base64 that is an image by its first bytes; history.py also passes on what is not.
fn looks_like_an_image(data: &str) -> bool {
    ["iVBORw0KGgo", "/9j/", "R0lGOD", "UklGR"]
        .iter()
        .any(|start| data.starts_with(start))
}

/// Records of any shape name messages by uuids that repeat, and may leave a task's last word
/// off the conversation's line: those differences are the Rust reader's own.
pub(crate) fn check_items(folder: &Path, answer: &Value, is_loose: bool) {
    let name = folder.display();
    let read = read(folder);
    let (mut items, is_partial) = rust_items(&read.items, read.earlier.is_some());
    let mut expected = python_items(answer);
    if is_loose && items.len() == expected.len() {
        for (mine, theirs) in items.iter_mut().zip(&mut expected) {
            for item in [&mut *mine, &mut *theirs] {
                if let Some(fields) = item.as_object_mut() {
                    fields.remove("ref");
                }
            }
            if mine.get("ended").is_none()
                && let Some(fields) = theirs.as_object_mut()
            {
                fields.remove("ended");
            }
        }
    }
    assert_eq!(items, expected, "{name}");
    assert_eq!(is_partial, answer["isPartial"].as_bool().unwrap(), "{name}");
}

pub(crate) fn check(folder: &Path, answer: &Value) {
    let name = folder.display();
    check_items(folder, answer, false);
    let read = read(folder);
    let mut history = open(folder);
    let (title, is_custom) = history.cli_title();
    assert_eq!(json!([title, is_custom]), answer["title"], "{name}");
    assert_eq!(listed(folder), python_listed(answer), "{name}");
    images(&read.items, &mut history, answer, folder);
}

pub(crate) fn listed(folder: &Path) -> Vec<Value> {
    let sources = [ListSource {
        instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
        folders: vec![folder.to_path_buf()],
        rules: Rules::default(),
        linux_only: Vec::new(),
    }];
    let deadline = Instant::now() + Duration::from_secs(10);
    list(&sources, None, None, deadline)
        .unwrap()
        .recent
        .iter()
        .map(|entry| {
            json!([
                entry.chat.session,
                entry.title,
                entry.updated_at.as_millisecond(),
                entry.is_headless
            ])
        })
        .collect()
}

pub(crate) fn python_listed(answer: &Value) -> Vec<Value> {
    answer["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            json!([
                row["id"],
                row["title"],
                row["updatedAt"],
                row["headless"].as_bool().unwrap_or(false)
            ])
        })
        .collect()
}

fn images(items: &[ChatItem], history: &mut History, answer: &Value, folder: &Path) {
    let name = folder.display();
    for item in items {
        let (Some(uuid), ItemBody::User { images, .. }) = (item.id.strip_prefix("u-"), &item.body)
        else {
            continue;
        };
        for (number, image) in images.iter().enumerate() {
            let python = &answer["images"][uuid][number];
            let mine = history.image(&image.id, 0).ok().map(|piece| {
                assert_eq!(piece.next, None, "fixtures keep images small");
                json!([serde_json::to_value(piece.media_type).unwrap(), piece.data])
            });
            match mine {
                Some(mine) => assert_eq!(&mine, python, "{name}"),
                // The bytes, not the label, say whether it is an image.
                None if python.is_array() => {
                    assert!(!looks_like_an_image(python[1].as_str().unwrap()), "{name}")
                }
                None => assert!(python.is_null(), "{name}"),
            }
        }
    }
}
