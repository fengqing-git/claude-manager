#![allow(dead_code)]

use std::fmt::Debug;

use cm_chat_proto::{ChatRef, InstanceId};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
pub const SESSION: &str = "33333333-2222-4333-8444-555555555555";
pub const AT: &str = "2026-11-21T08:00:00Z";

pub fn at() -> Timestamp {
    AT.parse().expect("a valid timestamp")
}

pub fn instance() -> InstanceId {
    INSTANCE.parse().expect("a valid id")
}

pub fn chat() -> ChatRef {
    ChatRef {
        instance: instance(),
        session: SESSION.to_owned(),
    }
}

pub fn chat_json() -> Value {
    json!({ "instance": INSTANCE, "session": SESSION })
}

/// `value` is written as `json` and read back from it unchanged.
#[track_caller]
pub fn pins<T>(value: &T, json: Value)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    assert_eq!(
        serde_json::to_value(value).expect("serializes"),
        json,
        "as written"
    );
    let read: T = serde_json::from_value(json).expect("deserializes");
    assert_eq!(&read, value, "as read");
}
