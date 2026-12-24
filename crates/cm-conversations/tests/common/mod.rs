#![allow(dead_code)]

pub mod strategies;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use cm_chat_proto::{ChatItem, ItemBody, ToolCall};
use cm_conversations::history::{self, History, Read, Storage};
use serde_json::{Value, json};

pub const KEY: &str = "11111111-2222-4333-8444-555555555555";
pub const OTHER: &str = "aaaaaaaa-2222-4333-8444-555555555555";
/// A 1×1 PNG.
pub const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAWLS3QwAAAABJRU5ErkJggg==";

pub fn user(uuid: &str, parent: Option<&str>, content: Value) -> Value {
    json!({"type": "user", "uuid": uuid, "parentUuid": parent,
        "message": {"role": "user", "content": content}})
}

pub fn assistant(uuid: &str, parent: Option<&str>, blocks: Value) -> Value {
    assistant_in(uuid, parent, blocks, &format!("m-{uuid}"))
}

pub fn assistant_in(uuid: &str, parent: Option<&str>, blocks: Value, message: &str) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parentUuid": parent,
        "message": {"id": message, "role": "assistant", "content": blocks}})
}

pub fn with(mut record: Value, field: &str, value: Value) -> Value {
    record[field] = value;
    record
}

pub fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

pub fn tool_use(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "tool_use", "id": id, "name": name, "input": input})
}

pub fn tool_result(id: &str, content: Value) -> Value {
    json!({"type": "tool_result", "tool_use_id": id, "content": content})
}

/// A person's words while Claude was working, as the CLI puts them in.
pub fn said_meanwhile(uuid: &str, parent: &str, words: &str) -> Value {
    json!({"type": "attachment", "uuid": uuid, "parentUuid": parent,
        "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": words,
            "origin": {"kind": "human"}}})
}

pub fn lines(records: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for record in records {
        bytes.extend_from_slice(record.to_string().as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

/// Writes the session `KEY` in `folder`: the records, then `raw` as it is.
pub fn write(folder: &Path, records: &[Value], raw: &[u8]) -> PathBuf {
    let path = folder.join(format!("{KEY}.jsonl"));
    let mut bytes = lines(records);
    bytes.extend_from_slice(raw);
    fs::write(&path, bytes).unwrap();
    path
}

pub fn append(folder: &Path, records: &[Value]) {
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(folder.join(format!("{KEY}.jsonl")))
        .unwrap();
    file.write_all(&lines(records)).unwrap();
}

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/history")
        .join(name)
}

pub fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

pub fn storage(folder: &Path) -> Storage {
    Storage::new(folder, KEY).unwrap()
}

pub fn read(folder: &Path) -> Read {
    history::read(storage(folder)).unwrap()
}

pub fn open(folder: &Path) -> History {
    History::open(storage(folder)).unwrap()
}

pub fn kind(item: &ChatItem) -> &'static str {
    match &item.body {
        ItemBody::User { .. } => "user",
        ItemBody::Assistant { .. } => "text",
        ItemBody::Thinking { .. } => "thinking",
        ItemBody::Tool(_) => "tool",
        ItemBody::Notice { code, .. } if code == "turn_stopped" => "stopped",
        ItemBody::Notice { .. } => "notice",
        ItemBody::TaskResult { .. } => "task",
        ItemBody::Worktree { .. } => "worktree",
        _ => "other",
    }
}

pub fn kinds(items: &[ChatItem]) -> Vec<&'static str> {
    items.iter().map(kind).collect()
}

/// The words of each message, reply and thought.
pub fn texts(items: &[ChatItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::User { text, .. }
            | ItemBody::Assistant { text, .. }
            | ItemBody::Thinking { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub fn calls(items: &[ChatItem]) -> Vec<&ToolCall> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Tool(call) => Some(call.as_ref()),
            _ => None,
        })
        .collect()
}

pub fn ids(items: &[ChatItem]) -> Vec<String> {
    items.iter().map(|item| item.id.clone()).collect()
}
