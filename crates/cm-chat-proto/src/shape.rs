//! The fields a viewer may send inside types the daemon also sends. Those stay lenient, so that
//! old viewers read new data; here the requests that carry them are held to the fields of this
//! version. Values are serde's to check: only names are looked at.

use serde::de::Error as _;
use serde_json::{Error, Value};

const CHAT_REF: &[&str] = &["instance", "session"];
const COMMAND: &[&str] = &["chat", "key", "action", "viewer"];
const ACTIONS: &[&str] = &[
    "send",
    "stop",
    "answer",
    "setMode",
    "setModel",
    "setEffort",
    "unqueue",
    "retry",
];
const ANSWERS: &[&str] = &["permission", "question", "plan", "subSession", "terminal"];
const PLAN_DECISIONS: &[&str] = &["approve", "keepPlanning"];

fn only(value: &Value, allowed: &'static [&'static str]) -> Result<(), Error> {
    let Some(object) = value.as_object() else {
        return Ok(());
    };
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(Error::unknown_field(key, allowed)),
        None => Ok(()),
    }
}

fn kind(value: &Value) -> &str {
    value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(crate) fn chat_ref(value: &Value) -> Result<(), Error> {
    match value.get("chat") {
        Some(chat) => only(chat, CHAT_REF),
        None => Ok(()),
    }
}

pub(crate) fn command(value: &Value) -> Result<(), Error> {
    only(value, COMMAND)?;
    chat_ref(value)?;
    match value.get("action") {
        Some(action) => self::action(action),
        None => Ok(()),
    }
}

fn action(value: &Value) -> Result<(), Error> {
    let fields: &'static [&'static str] = match kind(value) {
        "send" => &["kind", "text", "images", "when"],
        "stop" | "retry" => &["kind"],
        "answer" => &["kind", "card", "answer"],
        "setMode" => &["kind", "mode", "confirmDangerous"],
        "setModel" => &["kind", "model"],
        "setEffort" => &["kind", "level"],
        "unqueue" => &["kind", "entry", "isBackToBox"],
        other => return Err(Error::unknown_variant(other, ACTIONS)),
    };
    only(value, fields)?;
    match value.get("answer") {
        Some(answer) => self::answer(answer),
        None => Ok(()),
    }
}

fn answer(value: &Value) -> Result<(), Error> {
    match kind(value) {
        "permission" => only(value, &["kind", "decision", "option", "note"]),
        "question" => {
            only(value, &["kind", "answers", "isSkipped"])?;
            let answers = value.get("answers").and_then(Value::as_array);
            answers
                .into_iter()
                .flatten()
                .try_for_each(|item| only(item, &["labels", "other"]))
        }
        "plan" => {
            only(value, &["kind", "decision"])?;
            match value.get("decision") {
                Some(decision) => plan_decision(decision),
                None => Ok(()),
            }
        }
        "subSession" => only(value, &["kind", "isStarted"]),
        "terminal" => only(value, &["kind"]),
        other => Err(Error::unknown_variant(other, ANSWERS)),
    }
}

fn plan_decision(value: &Value) -> Result<(), Error> {
    match kind(value) {
        "approve" => only(value, &["kind", "then"]),
        "keepPlanning" => only(value, &["kind", "note"]),
        other => Err(Error::unknown_variant(other, PLAN_DECISIONS)),
    }
}
