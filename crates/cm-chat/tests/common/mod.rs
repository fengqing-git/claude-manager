#![allow(dead_code)]

use cm_chat::wire::{BridgeEvent, BridgeMessage, parse_line};
use pretty_assertions::assert_eq;
use serde_json::{Map, Number, Value, json};

/// The message of a line that must be sound.
pub fn message(value: Value) -> BridgeMessage {
    parse_line(&value.to_string()).expect("a sound line")
}

/// The event of `{"type":"event","event":raw}`, which must be sound.
pub fn bridge_event(raw: Value) -> BridgeEvent {
    match message(json!({ "type": "event", "event": raw })) {
        BridgeMessage::Event { event } => event,
        other => panic!("not an event: {other:?}"),
    }
}

/// Numbers compare by value, as JavaScript's do: `12` and `12.0` are one number.
pub fn normalize(value: Value) -> Value {
    match value {
        Value::Number(number) => number
            .as_f64()
            .and_then(Number::from_f64)
            .map_or(Value::Null, Value::Number),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, normalize(value)))
                .collect(),
        ),
        other => other,
    }
}

/// What the parser makes of `line`, in the shape the desktop's parser gave it; `None` for a
/// line it refuses.
pub fn parse_text(line: &str) -> Option<Value> {
    parse_line(line)
        .ok()
        .map(|message| normalize(serde_json::to_value(message).expect("serializes")))
}

pub fn parse(value: &Value) -> Option<Value> {
    parse_text(&value.to_string())
}

/// The event the parser reads from `{"type":"event","event":raw}`.
pub fn event_of(raw: &Value) -> Option<Value> {
    let message = parse(&json!({ "type": "event", "event": raw }))?;
    message.get("event").cloned()
}

/// `base` with `fields` laid over it; a `None` field is left out, as JavaScript's `undefined`.
pub fn with(base: &Value, fields: &[(&str, Option<Value>)]) -> Value {
    let mut merged: Map<String, Value> = base.as_object().cloned().unwrap_or_default();
    for (key, value) in fields {
        match value {
            Some(value) => {
                merged.insert((*key).to_owned(), value.clone());
            }
            None => {
                merged.remove(*key);
            }
        }
    }
    Value::Object(merged)
}

#[track_caller]
pub fn assert_equal(actual: Option<Value>, expected: &Value) {
    assert_eq!(actual, Some(normalize(expected.clone())));
}

/// Jest's `toMatchObject`: every field `expected` names is in `actual`, recursively.
pub fn matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|found| matches(found, value))),
        (Value::Array(actual), Value::Array(expected)) => {
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(found, value)| matches(found, value))
        }
        (actual, expected) => *actual == normalize(expected.clone()),
    }
}

#[track_caller]
pub fn assert_matches(actual: Option<Value>, expected: &Value) {
    let actual = actual.unwrap_or_else(|| panic!("refused a line that should match {expected}"));
    assert!(
        matches(&actual, expected),
        "{actual}\ndoes not match\n{expected}"
    );
}
