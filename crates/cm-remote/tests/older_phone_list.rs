//! What a phone already out there reads of its computer's lists of conversations, an account's and
//! `chat.list`: its types as they were in the version it was built with (90a744dec, which the
//! app's 0.1.3 pins), read from what this version writes. They are copied here as they were and
//! stay so.
#![allow(clippy::unwrap_used, dead_code)]

mod api_support;

use api_support::list::{answer_json, child_json, row_json};
use api_support::{AT, INSTANCE, SESSION, chat_json, from_json};
use cm_chat_proto::{ChatRef, InstanceId, Timestamp};
use cm_remote::api::{
    ApiEvent, ApiResponse, AskedBy, ComputerEvent, ListChange, ListChanges, ListChat, Method,
    PhoneListEntry, PhoneListPage,
};
use pretty_assertions::assert_eq;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

fn or_unknown<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldState {
    NeedsApproval,
    NeedsAnswer,
    NeedsPlanReview,
    Replying,
    Idle,
    Finished,
    Failed,
    #[serde(other)]
    Unknown,
}

fn unknown_state() -> OldState {
    OldState::Unknown
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldNeed {
    Approval {
        tool: String,
        subject: String,
    },
    Questions {
        count: u8,
    },
    PlanReview,
    Terminal {
        reason: OldReason,
        #[serde(default)]
        is_expired: bool,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldReason {
    Question,
    Plan,
    Permission,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldListChat {
    chat: ChatRef,
    project: String,
    #[serde(default)]
    parent: Option<String>,
    title: String,
    #[serde(default)]
    pin: Option<u32>,
    updated_at: Timestamp,
    #[serde(default = "unknown_state")]
    state: OldState,
    #[serde(default, deserialize_with = "or_unknown")]
    need: Option<OldNeed>,
    #[serde(default)]
    is_unseen: bool,
    #[serde(default)]
    said: Option<String>,
    #[serde(default)]
    tasks: Vec<Value>,
    #[serde(default)]
    more_tasks: u32,
    #[serde(default)]
    rev: u64,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldAccountList {
    account: InstanceId,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    rows: Vec<OldListChat>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldListChanges {
    account: InstanceId,
    #[serde(default)]
    changes: Vec<OldListChange>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldListChange {
    Row {
        row: Box<OldListChat>,
    },
    #[serde(other)]
    Other,
}

/// An entry of `chat.list`.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldEntry {
    chat: ChatRef,
    title: String,
    project: String,
    #[serde(default)]
    worktree: Option<String>,
    updated_at: Timestamp,
    state: OldState,
    #[serde(default)]
    need: Option<OldNeed>,
    #[serde(default)]
    is_unseen: bool,
    #[serde(default)]
    is_linux_only: bool,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    is_headless: bool,
    #[serde(default)]
    previous: Vec<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldPage {
    #[serde(default)]
    live: Vec<OldEntry>,
    #[serde(default)]
    recent: Vec<OldEntry>,
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldComputerEvent {
    ChatListChanged {
        entry: Box<OldEntry>,
    },
    #[serde(other)]
    Other,
}

/// Every word for who asks, one of a later version's, and what is no word.
fn askers() -> [Value; 5] {
    [
        json!("claude"),
        json!("codex"),
        json!("claudeManager"),
        json!("another"),
        json!({ "kind": "team" }),
    ]
}

/// Every state that waits on the person, with what it waits for.
fn waiting() -> [(&'static str, Value, OldNeed); 4] {
    [
        (
            "needsApproval",
            json!({ "kind": "approval", "tool": "Bash", "subject": "npm test" }),
            OldNeed::Approval {
                tool: "Bash".to_owned(),
                subject: "npm test".to_owned(),
            },
        ),
        (
            "needsAnswer",
            json!({ "kind": "questions", "count": 1 }),
            OldNeed::Questions { count: 1 },
        ),
        (
            "needsPlanReview",
            json!({ "kind": "planReview" }),
            OldNeed::PlanReview,
        ),
        (
            "needsAnswer",
            json!({ "kind": "terminal", "reason": "question", "isExpired": true }),
            OldNeed::Terminal {
                reason: OldReason::Question,
                is_expired: true,
            },
        ),
    ]
}

/// It words what a conversation waits for by `need` alone, whoever is said to ask it.
#[test]
fn a_row_reads_the_same_whoever_is_said_to_ask() {
    for (state, need, read) in waiting() {
        let mut row = row_json();
        row["state"] = json!(state);
        row["need"] = need;
        row.as_object_mut().unwrap().remove("askedBy");
        let before: OldListChat = from_json(row.clone());
        assert_eq!(before.need, Some(read));
        for asker in askers() {
            row["askedBy"] = asker;
            assert_eq!(from_json::<OldListChat>(row.clone()), before, "{row}");
        }
    }
}

/// The whole list, and a change to one of its rows, as this version writes them.
#[test]
fn what_this_version_writes_reads_as_before() {
    let row = |asked_by: Option<AskedBy>| ListChat {
        asked_by,
        ..from_json(row_json())
    };
    let list = |asked_by: Option<AskedBy>| -> OldAccountList {
        let ApiResponse::GetList(mut page) = api_support::list::answer(Method::GetList) else {
            panic!("not a list");
        };
        page.rows = vec![row(asked_by), from_json(child_json())];
        let body = ApiResponse::GetList(page).encode().unwrap();
        serde_json::from_slice(&body).unwrap()
    };
    let changes = |asked_by: Option<AskedBy>| -> OldListChanges {
        let event = ApiEvent::List(ListChanges {
            changes: vec![ListChange::Row {
                row: Box::new(row(asked_by)),
            }],
            ..from_json(json!({ "account": INSTANCE, "revision": 9 }))
        });
        serde_json::from_slice(&event.encode().unwrap()).unwrap()
    };
    let (listed, changed) = (list(None), changes(None));
    assert_eq!(listed.rows.len(), 2);
    assert!(matches!(&changed.changes[..], [OldListChange::Row { .. }]));
    for asker in [AskedBy::Claude, AskedBy::Codex, AskedBy::ClaudeManager] {
        assert_eq!(list(Some(asker)), listed);
        assert_eq!(changes(Some(asker)), changed);
    }
    let sample: OldAccountList = from_json(answer_json(Method::GetList));
    assert_eq!(sample, listed);
}

/// `chat.list` and the event about one of its open conversations, which 「需要你」 is made of.
#[test]
fn an_open_conversation_reads_the_same_whoever_is_said_to_ask() {
    for (state, need, read) in waiting() {
        let mut entry = json!({
            "chat": chat_json(), "title": "Fix the login page", "project": "app",
            "worktree": "fix-login", "updatedAt": AT, "state": state, "need": need,
            "isUnseen": false, "isLinuxOnly": false, "parent": SESSION, "isHeadless": false,
        });
        let page = |entry: &Value| -> OldPage {
            let entry: PhoneListEntry = from_json(entry.clone());
            let page = PhoneListPage {
                live: vec![entry.clone()],
                recent: vec![entry],
                cursor: Some("c2".to_owned()),
            };
            let body = ApiResponse::ListChats(page).encode().unwrap();
            serde_json::from_slice(&body).unwrap()
        };
        let event = |entry: &Value| -> OldComputerEvent {
            let entry = from_json(entry.clone());
            let event = ApiEvent::Computer(ComputerEvent::ChatListChanged { entry });
            serde_json::from_slice(&event.encode().unwrap()).unwrap()
        };
        let before: OldEntry = from_json(entry.clone());
        let (listed, changed) = (page(&entry), event(&entry));
        assert_eq!(before.need, Some(read));
        assert_eq!(listed.live, [before]);
        assert_eq!(listed.recent, listed.live);
        for asker in askers() {
            entry["askedBy"] = asker;
            assert_eq!(page(&entry), listed, "{entry}");
            assert_eq!(event(&entry), changed, "{entry}");
            let raw: OldPage = from_json(json!({
                "live": [entry], "recent": [entry], "cursor": "c2",
            }));
            assert_eq!(raw, listed, "{entry}");
        }
        assert!(matches!(changed, OldComputerEvent::ChatListChanged { .. }));
    }
}
