//! Version tolerance runs one way: what the computer sends reads on an older phone, with
//! fallbacks for what it does not know, and what a phone sends is read strictly.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::{INSTANCE, chat_json, sound_requests};
use cm_chat_proto::ChatOpened;
use cm_remote::api::{
    AccountState, ApiError, ApiEvent, ApiRequest, ApiResponse, BusyReason, ComputerEvent,
    ComputerInfo, ComputerPlatform, Method, Missing, PartingReason, PhoneCapability, SessionEvent,
    StreamKind,
};
use cm_remote::{ErrorCode, RemoteError};
use serde_json::{Value, json};

fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("reads")
}

fn description(extra: Value) -> Value {
    let mut value = json!({
        "name": "Studio", "platform": "mac", "appVersion": "9.0.0",
        "chat": { "protocol": 2, "minProtocol": 1, "capabilities": ["images", "teleport"] },
        "methods": ["computer.get", "chat.list", "chat.react"],
        "capabilities": ["view", "summon"],
        "accounts": [{ "id": INSTANCE, "name": "Work", "colorIndex": 9, "state": { "kind": "running" } }],
    });
    for (key, field) in extra.as_object().unwrap() {
        value[key] = field.clone();
    }
    value
}

#[test]
fn a_newer_computers_description_reads_with_fallbacks() {
    let info: ComputerInfo = read(description(json!({
        "platform": "linux",
        "uptimeSeconds": 300,
        "accounts": [
            { "id": INSTANCE, "name": "Work", "colorIndex": 1, "state": { "kind": "hibernating" }, "tier": "max" },
            { "id": INSTANCE, "name": "Kuro", "colorIndex": 2, "state": { "kind": "starting", "percent": "half" } },
        ],
    })));
    assert_eq!(info.platform, ComputerPlatform::Unknown);
    assert!(info.capabilities.contains(PhoneCapability::View));
    assert!(!info.capabilities.contains(PhoneCapability::Unknown));
    assert!(info.serves(Method::ListChats) && !info.serves(Method::ChatImage));
    assert_eq!(info.accounts[0].state, AccountState::Unknown);
    assert_eq!(info.accounts[1].state, AccountState::Unknown);
    assert!(!info.accounts[1].is_startable);
}

#[test]
fn a_description_without_switches_grants_nothing() {
    let mut value = description(json!({}));
    let object = value.as_object_mut().unwrap();
    object.remove("capabilities");
    object.remove("methods");
    let info: ComputerInfo = read(value);
    assert_eq!(info.capabilities.iter().count(), 0);
    assert!(Method::ALL.iter().all(|method| !info.serves(*method)));
}

#[test]
fn newer_events_read_as_unknown_and_keep_their_place() {
    let computer = ApiEvent::decode(
        StreamKind::Computer,
        br#"{"kind":"batteryLow","percent":5}"#,
    )
    .unwrap();
    assert_eq!(computer, ApiEvent::Computer(ComputerEvent::Unknown));
    let session = ApiEvent::decode(StreamKind::Session, br#"{"kind":"maintenance"}"#).unwrap();
    assert_eq!(session, ApiEvent::Session(SessionEvent::Unknown));
    let parting: SessionEvent = read(json!({ "kind": "parting", "reason": "updating", "eta": 3 }));
    assert_eq!(
        parting,
        SessionEvent::Parting {
            reason: PartingReason::Unknown
        }
    );
    let renamed: ComputerEvent = read(json!({ "kind": "renamed", "name": "書房", "icon": "imac" }));
    assert_eq!(
        renamed,
        ComputerEvent::Renamed {
            name: "書房".to_owned()
        }
    );
}

#[test]
fn newer_answers_read_with_their_unknown_parts_left_aside() {
    let watch = ApiResponse::decode(
        Method::OpenChat,
        json!({ "subscription": 4, "sequence": 1, "opened": { "kind": "delta", "bytes": 3 }, "ttl": 9 })
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let ApiResponse::OpenChat(watch) = watch else {
        panic!("expected chat.open's answer");
    };
    assert_eq!(watch.opened, ChatOpened::Unknown);
    let upload = ApiResponse::decode(
        Method::BeginImage,
        br#"{"upload":"u1","partBytes":65536,"resumable":true}"#,
    );
    assert!(upload.is_ok());
    let busy: ApiError = read(json!({ "code": "busy", "params": { "reason": "thermal" } }));
    assert_eq!(
        busy,
        ApiError::Busy {
            reason: BusyReason::Unknown
        }
    );
    let missing: ApiError = read(json!({ "code": "notFound", "params": { "what": "planet" } }));
    assert_eq!(
        missing,
        ApiError::NotFound {
            what: Missing::Unknown
        }
    );
    let newer = RemoteError {
        code: ErrorCode::Forbidden,
        message: json!({ "code": "lockedOut", "params": {} }).to_string(),
    };
    assert_eq!(
        ApiError::from_remote(&newer),
        ApiError::Unrecognized {
            category: ErrorCode::Forbidden
        }
    );
}

#[test]
fn every_request_but_the_first_refuses_a_field_it_does_not_know() {
    for request in sound_requests() {
        let mut value: Value = serde_json::from_slice(&request.encode().unwrap()).unwrap();
        value["addedLater"] = json!(true);
        let decoded = ApiRequest::decode_granted(
            request.method(),
            value.to_string().as_bytes(),
            &api_support::chat::granted(),
        );
        if request.method() == Method::GetComputer {
            assert!(decoded.is_ok());
        } else {
            let error = decoded.unwrap_err().to_api_error();
            let expected = ApiError::Invalid {
                field: "body".to_owned(),
            };
            assert_eq!(error, expected, "{:?}", request.method());
        }
    }
}

#[test]
fn requests_refuse_kinds_and_values_they_do_not_know() {
    let cases = [
        (
            Method::Command,
            json!({ "chat": chat_json(), "key": "k", "action": { "kind": "rewind", "to": "x" } }),
        ),
        (
            Method::Command,
            json!({ "chat": chat_json(), "key": "k", "action": { "kind": "setMode", "mode": "yolo" } }),
        ),
        (
            Method::BeginImage,
            json!({ "account": INSTANCE, "mediaType": "image/heic", "bytes": 1 }),
        ),
        (
            Method::SetNotifications,
            json!({ "language": "en", "isDetailed": true, "kinds": ["weekly"] }),
        ),
        (
            Method::StartChat,
            json!({ "account": INSTANCE, "folder": "f1", "key": "k", "text": "hi", "mode": "yolo" }),
        ),
        (
            Method::AccountAvatar,
            json!({ "account": INSTANCE, "version": "../avatar.png" }),
        ),
        (
            Method::AccountAvatar,
            json!({ "account": INSTANCE, "version": "" }),
        ),
        (
            Method::AccountAvatar,
            json!({ "account": INSTANCE, "version": "a".repeat(65) }),
        ),
        (
            Method::RefreshPanel,
            json!({ "chat": chat_json(), "part": "everything" }),
        ),
        (
            Method::ChatSetting,
            json!({ "chat": chat_json(), "key": "k", "action": { "kind": "theme" } }),
        ),
        (
            Method::BranchChat,
            json!({ "chat": chat_json(), "key": "k", "kind": "merge", "from": "i" }),
        ),
        (
            Method::StartChat,
            json!({
                "account": INSTANCE, "folder": "f1", "key": "k", "text": "hi",
                "worktree": { "base": "tag" },
            }),
        ),
        (
            Method::ChatPanel,
            json!({ "chat": { "instance": INSTANCE, "session": "x", "path": "/" } }),
        ),
    ];
    let granted = api_support::chat::granted();
    for (method, value) in cases {
        let decoded = ApiRequest::decode_granted(method, value.to_string().as_bytes(), &granted);
        assert!(decoded.is_err(), "{method:?} took {value}");
    }
}

#[test]
fn a_newer_computers_conversation_answers_read_with_fallbacks() {
    let mut panel = api_support::chat::panel_json();
    panel["theme"] = json!("dark");
    panel["plan"][0]["status"] = json!("blocked");
    panel["commands"][0]["route"] = json!("sheet");
    panel["tasks"][0]["kind"] = json!("cron");
    panel["tasks"][0]["state"] = json!("paused");
    panel["mcpServers"][0]["status"] = json!("sleeping");
    panel["mcpServers"][0]["source"] = json!("remote");
    panel["engine"]["engine"] = json!("api");
    panel["outcomes"][0]["result"] = json!("partly");
    let ApiResponse::ChatPanel(panel) =
        ApiResponse::decode(Method::ChatPanel, panel.to_string().as_bytes()).unwrap()
    else {
        panic!("expected the panel");
    };
    use cm_remote::api::{
        PanelMcpSource, PanelMcpStatus, PanelOutcomeResult, PanelPlanStatus, PanelTaskKind,
        PanelTaskState, SlashRoute,
    };
    assert_eq!(panel.plan[0].status, PanelPlanStatus::Unknown);
    assert_eq!(panel.commands[0].route, SlashRoute::Unknown);
    assert_eq!(panel.tasks[0].kind, PanelTaskKind::Unknown);
    assert_eq!(panel.tasks[0].state, PanelTaskState::Unknown);
    let server = &panel.mcp_servers.as_ref().unwrap()[0];
    assert_eq!(server.status, PanelMcpStatus::Unknown);
    assert_eq!(server.source, Some(PanelMcpSource::Unknown));
    assert_eq!(panel.engine.unwrap().engine, None);
    assert_eq!(panel.outcomes[0].result, PanelOutcomeResult::Unknown);

    let page = ApiResponse::decode(
        Method::ToolDetail,
        json!({ "detail": { "kind": "hologram" }, "output": "ok", "outputTotal": 2, "ttl": 1 })
            .to_string()
            .as_bytes(),
    );
    let Ok(ApiResponse::ToolDetail(page)) = page else {
        panic!("expected a page");
    };
    assert_eq!(page.detail, Some(cm_chat_proto::ToolDetail::Unknown));
    let removal = ApiResponse::decode(Method::RemoveWorktree, br#"{"outcome":"archived"}"#);
    assert_eq!(
        removal.unwrap(),
        ApiResponse::RemoveWorktree(cm_remote::api::WorktreeRemoval::Unknown)
    );
    let status = ApiResponse::decode(
        Method::WorktreeStatus,
        br#"{"id":"w1","name":"a","merge":"rebased","path":"/x"}"#,
    );
    let Ok(ApiResponse::WorktreeStatus(status)) = status else {
        panic!("expected the status");
    };
    assert_eq!(status.merge, cm_remote::api::WorktreeMerge::Unknown);

    let changes = ApiEvent::decode(
        StreamKind::Panel,
        json!({ "chat": chat_json(), "revision": 4, "parts": [{ "part": "weather" }] })
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let ApiEvent::Panel(changes) = changes else {
        panic!("expected the panel's event");
    };
    assert_eq!(changes.parts, [cm_remote::api::PanelPart::Unknown]);
    let mut panel = cm_remote::api::ChatPanel::empty(api_support::chat());
    assert!(
        !panel.apply(changes),
        "a part it cannot read asks for the panel again"
    );

    let info: ComputerInfo = read(description(json!({ "features": ["crew2", "crew9"] })));
    assert!(info.has(cm_remote::api::PhoneFeature::Crew2));
    assert!(!info.has(cm_remote::api::PhoneFeature::Unknown));
}

#[test]
fn the_description_names_this_phone_when_the_computer_does() {
    let older: ComputerInfo = read(description(json!({})));
    assert_eq!(older.chat.viewer, None);
    let newer: ComputerInfo = read(description(json!({
        "chat": {
            "protocol": 1, "minProtocol": 1, "capabilities": ["images"],
            "viewer": { "id": "phone-1", "name": "Zoe 的 Pixel", "color": 3 },
        },
    })));
    let viewer = newer.chat.viewer.unwrap();
    assert_eq!(
        (viewer.id.as_str(), viewer.name.as_deref()),
        ("phone-1", Some("Zoe 的 Pixel"))
    );
    let nameless: ComputerInfo = read(description(json!({
        "chat": { "protocol": 1, "minProtocol": 1, "viewer": { "id": "phone-1" } },
    })));
    assert_eq!(nameless.chat.viewer.unwrap().name, None);
}

#[test]
fn a_newer_computers_options_read_with_their_unknown_modes_kept_apart() {
    let options = ApiResponse::decode(
        Method::AccountOptions,
        json!({
            "models": [{ "id": "opus", "label": "Opus", "tier": "max" }],
            "modes": [
                { "id": "somethingNewer", "label": "Something newer", "isDangerous": true },
                { "id": "plan", "label": "Plan mode", "isAllowed": true, "hint": "read only" },
            ],
            "mode": "somethingNewer",
            "effort": "high",
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let ApiResponse::AccountOptions(options) = options else {
        panic!("expected account.options' answer");
    };
    assert_eq!(options.models[0].id, "opus");
    assert_eq!(
        options.modes[0].id,
        cm_chat_proto::PermissionModeId::Unknown
    );
    assert!(!options.modes[0].is_allowed);
    assert!(options.modes[1].is_allowed);
    assert_eq!(options.mode, Some(cm_chat_proto::PermissionModeId::Unknown));
}
