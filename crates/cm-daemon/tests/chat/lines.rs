//! Lines the bridge writes, as the plugin says them.

use serde_json::{Value, json};

pub fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

pub fn permission(id: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "permission", "tool": "Bash", "input": {"command": "ls"}, "canRemember": false })
}

pub fn turn_start(turn: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn }))
}

pub fn turn_end(turn: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": "answer", "detail": "" }))
}

pub fn text(turn: &str, block: &str, text: &str) -> Value {
    event(json!({ "kind": "text", "turn": turn, "block": block, "text": text }))
}

pub fn user(text: &str) -> Value {
    event(json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 }))
}

/// The `uuid` Claude Code's record gave the message just shown.
pub fn user_ref(reference: &str, text: &str) -> Value {
    event(json!({ "kind": "user_ref", "ref": reference, "text": text }))
}

/// A turn that says `words`.
pub fn turn(name: &str, words: &str) -> Vec<Value> {
    vec![
        turn_start(name),
        text(name, &format!("{name}-b"), words),
        turn_end(name),
    ]
}
