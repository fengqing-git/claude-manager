//! What the phone of the first list version (f734aca, built with 717aea08f's contract) reads of a
//! computer of the second version, and what that computer makes of its requests: its types as
//! they were there, copied and kept so. It asks for nothing new, so it is described byte for byte
//! as before and its requests are read as before.
#![allow(clippy::unwrap_used, dead_code)]

mod api_support;

use std::time::Instant;

use api_support::{FakeComputer, chat_json};
use cm_chat_proto::Capability;
use cm_remote::api::{
    ApiError, ApiRequest, Dispatcher, Method, Missing, PhoneCapabilities, RateLimits,
};
use cm_remote::{Request, RequestId};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldChatCapability {
    Images,
    Queue,
    PlanModes,
    FullAccess,
    ItemText,
    History,
    SlashCommands,
    Tasks,
    SubSessions,
    Terminal,
    DesktopControls,
    ImageParts,
    SkipQuestions,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum OldMissing {
    Account,
    Conversation,
    Item,
    Card,
    Image,
    Folder,
    Upload,
    Text,
    Project,
    Member,
    Worker,
    Goal,
    Task,
    Lineup,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(
    tag = "code",
    content = "params",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum OldError {
    NotFound {
        what: OldMissing,
    },
    Unsupported {
        what: String,
    },
    Invalid {
        field: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldHelloReply {
    protocol: u32,
    min_protocol: u32,
    #[serde(default)]
    capabilities: Vec<OldChatCapability>,
    #[serde(default)]
    viewer: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldComputerInfo {
    name: String,
    platform: Value,
    app_version: String,
    chat: OldHelloReply,
    #[serde(default)]
    methods: Vec<String>,
    #[serde(default)]
    capabilities: Vec<Value>,
    #[serde(default)]
    accounts: Vec<Value>,
}

/// Its `computer.get`: the first version's capabilities, no features.
fn old_hello() -> Value {
    json!({ "chat": { "protocol": 1, "capabilities": Capability::V1 } })
}

fn ask(
    dispatcher: &mut Dispatcher,
    computer: &mut FakeComputer,
    method: &str,
    body: &Value,
) -> Result<Value, ApiError> {
    let request = Request {
        id: RequestId(1),
        method: method.to_owned(),
        body: Zeroizing::new(body.to_string().into_bytes()),
    };
    dispatcher
        .handle(computer, &mut RateLimits::new(), &request, Instant::now())
        .map(|body| serde_json::from_slice(&body).unwrap())
        .map_err(|error| ApiError::from_remote(&error))
}

/// The computer serves everything and offers every capability and feature; a phone that asked
/// for none is told what the first version told it, and no more.
#[test]
fn a_phone_that_asks_for_nothing_new_is_described_as_before() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    let info = ask(&mut dispatcher, &mut computer, "computer.get", &old_hello()).unwrap();
    let keys: Vec<&str> = info
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "accounts",
            "appVersion",
            "capabilities",
            "chat",
            "methods",
            "name",
            "platform"
        ]
    );
    assert_eq!(info["chat"]["capabilities"], json!(Capability::V1));
    assert!(dispatcher.granted().chat().is_empty());
    assert!(dispatcher.granted().features().is_empty());
    let read: OldComputerInfo = serde_json::from_value(info).unwrap();
    assert!(
        read.chat
            .capabilities
            .iter()
            .all(|capability| *capability != OldChatCapability::Unknown)
    );
    for name in ["computer.get", "chat.command", "list.get", "crew.overview"] {
        assert!(read.methods.iter().any(|method| method == name), "{name}");
    }
}

/// What it already sends is read as before: nothing new is taken from it, and what the second
/// version opens is still refused it, for the same reasons.
#[test]
fn its_requests_are_read_as_before() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    ask(&mut dispatcher, &mut computer, "computer.get", &old_hello()).unwrap();
    let command = |action: Value| json!({ "chat": chat_json(), "key": "k-1", "action": action });
    for (action, what) in [
        (json!({ "kind": "setEffort", "level": "max" }), "setEffort"),
        (json!({ "kind": "retry" }), "retry"),
        (
            json!({ "kind": "send", "text": "/compact" }),
            "slashCommand",
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "subSession", "isStarted": true } }),
            "subSession",
        ),
    ] {
        let refused = ask(
            &mut dispatcher,
            &mut computer,
            "chat.command",
            &command(action),
        );
        assert_eq!(
            refused,
            Err(ApiError::Unsupported {
                what: what.to_owned()
            }),
            "{what}"
        );
    }
    let send = command(json!({ "kind": "send", "text": "run the tests" }));
    assert!(ask(&mut dispatcher, &mut computer, "chat.command", &send).is_ok());
    let start = json!({
        "account": api_support::INSTANCE, "folder": "f1", "key": "k", "text": "hi",
    });
    assert!(ask(&mut dispatcher, &mut computer, "chat.start", &start).is_ok());
    let mut in_worktree = start;
    in_worktree["worktree"] = json!({ "name": "w" });
    assert_eq!(
        ask(&mut dispatcher, &mut computer, "chat.start", &in_worktree),
        Err(ApiError::Unsupported {
            what: "worktreeStart".to_owned()
        })
    );
    let detail = json!({ "chat": chat_json(), "item": "i-1" });
    assert_eq!(
        ask(&mut dispatcher, &mut computer, "chat.toolDetail", &detail),
        Err(ApiError::Unsupported {
            what: "fullItems".to_owned()
        })
    );
}

/// The new refusals and kinds read as ones it knows, or as `unknown`.
#[test]
fn the_new_refusals_and_kinds_read_as_ones_it_knows() {
    let read =
        |error: ApiError| -> OldError { serde_json::from_str(&error.to_remote().message).unwrap() };
    for what in [
        Missing::Ask,
        Missing::Watch,
        Missing::Job,
        Missing::Worktree,
        Missing::Agent,
        Missing::File,
    ] {
        assert_eq!(
            read(ApiError::NotFound { what }),
            OldError::NotFound {
                what: OldMissing::Unknown
            }
        );
    }
    for what in ["notYet", "terminalMenu", "fullItems", "worktreeStart"] {
        assert_eq!(
            read(ApiError::Unsupported {
                what: what.to_owned()
            }),
            OldError::Unsupported {
                what: what.to_owned()
            }
        );
    }
    let capabilities: Vec<OldChatCapability> =
        serde_json::from_value(json!(Capability::PHONE)).unwrap();
    assert_eq!(capabilities.len(), Capability::PHONE.len());
    assert!(capabilities.contains(&OldChatCapability::Unknown));
    assert!(capabilities.contains(&OldChatCapability::SlashCommands));
}

/// A method it never heard of is not one it calls; the ones it calls keep their names.
#[test]
fn the_new_methods_are_names_it_leaves_aside() {
    for name in [
        "chat.toolDetail",
        "chat.panel",
        "chat.watchPanel",
        "chat.branch",
        "worktree.remove",
        "crew.inbox",
        "crew.batch",
    ] {
        let method = Method::from_name(name).unwrap_or_else(|| panic!("{name}"));
        assert!(method.name().len() <= cm_remote::MAX_METHOD_LEN);
    }
    let first = api_support::sound_requests()
        .into_iter()
        .find(|request| request.method() == Method::GetComputer)
        .unwrap();
    let body = first.encode().unwrap();
    let written: Value = serde_json::from_slice(&body).unwrap();
    assert!(written.get("features").is_none());
    assert!(ApiRequest::decode(Method::GetComputer, &body).is_ok());
}
