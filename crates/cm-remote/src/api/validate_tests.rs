use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::api::{ApiError, ApiRequest, Method};

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
const SESSION: &str = "33333333-2222-4333-8444-555555555555";
const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn chat() -> Value {
    json!({ "instance": INSTANCE, "session": SESSION })
}

fn decode(method: Method, value: &Value) -> Result<ApiRequest, ApiError> {
    ApiRequest::decode(method, value.to_string().as_bytes()).map_err(|error| error.to_api_error())
}

#[track_caller]
fn refused(method: Method, value: Value) -> ApiError {
    match decode(method, &value) {
        Ok(request) => panic!("took {request:?} from {value}"),
        Err(error) => error,
    }
}

/// One sound body of each request this contract defines itself.
fn own_requests() -> Vec<(Method, Value)> {
    vec![
        (Method::WatchComputer, json!({})),
        (Method::Forget, json!({})),
        (Method::StartAccount, json!({ "account": INSTANCE })),
        (Method::ListFolders, json!({ "account": INSTANCE })),
        (
            Method::StartChat,
            json!({ "account": INSTANCE, "folder": "f1", "key": "k", "text": "hi" }),
        ),
        (
            Method::BeginImage,
            json!({ "account": INSTANCE, "mediaType": "image/png", "bytes": 10 }),
        ),
        (
            Method::ImagePart,
            json!({ "upload": "u1", "offset": 0, "data": "AAAA", "sha256": HASH }),
        ),
        (Method::FinishImage, json!({ "upload": "u1" })),
        (Method::CancelImage, json!({ "upload": "u1" })),
        (Method::SetVisible, json!({ "chat": chat() })),
        (Method::AccountOptions, json!({ "account": INSTANCE })),
        (
            Method::SetNotifications,
            json!({ "language": "zh-Hant-TW", "isDetailed": false, "kinds": ["needsYou"] }),
        ),
    ]
}

#[test]
fn takes_each_sound_request_and_refuses_any_field_it_does_not_know() {
    for (method, value) in own_requests() {
        assert!(decode(method, &value).is_ok(), "{method:?}: {value}");
        let mut extended = value.clone();
        extended["priority"] = json!(1);
        assert_eq!(
            refused(method, extended),
            ApiError::invalid("body"),
            "{method:?}"
        );
    }
    let mut in_chat = json!({ "chat": chat() });
    in_chat["chat"]["computer"] = json!("c");
    assert_eq!(
        refused(Method::SetVisible, in_chat),
        ApiError::invalid("chat")
    );
}

#[test]
fn the_first_request_of_a_session_is_read_leniently() {
    let newer = json!({
        "chat": { "protocol": 3, "capabilities": ["images", "holograms"], "theme": "dark" },
        "deviceClass": "foldable",
    });
    let Ok(ApiRequest::GetComputer(request)) = decode(Method::GetComputer, &newer) else {
        panic!("a newer phone's hello was refused");
    };
    assert_eq!(request.chat.protocol, 3);
}

#[test]
fn refuses_what_only_the_desktop_may_ask_of_a_conversation() {
    let command = |action: Value| json!({ "chat": chat(), "key": "k", "action": action });
    for (action, what) in [
        (json!({ "kind": "setEffort", "level": "max" }), "setEffort"),
        (json!({ "kind": "retry" }), "retry"),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "subSession", "isStarted": true } }),
            "subSession",
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "terminal" } }),
            "terminal",
        ),
        (
            json!({ "kind": "send", "text": "  /compact" }),
            "slashCommand",
        ),
    ] {
        assert_eq!(
            refused(Method::Command, command(action)),
            ApiError::unsupported(what)
        );
    }
    let start = json!({
        "account": INSTANCE, "folder": "f1", "key": "k", "text": "hi", "worktree": "feature",
    });
    assert_eq!(refused(Method::StartChat, start), ApiError::invalid("body"));
}

#[test]
fn takes_a_queued_message_back_into_the_box_or_out_of_the_queue() {
    for action in [
        json!({ "kind": "unqueue", "entry": "q1", "isBackToBox": true }),
        json!({ "kind": "unqueue", "entry": "q1" }),
    ] {
        let body = json!({ "chat": chat(), "key": "k", "action": action });
        assert!(
            matches!(decode(Method::Command, &body), Ok(ApiRequest::Command(_))),
            "{body}"
        );
    }
    let nameless =
        json!({ "chat": chat(), "key": "k", "action": { "kind": "unqueue", "entry": "" } });
    assert_eq!(
        refused(Method::Command, nameless),
        ApiError::invalid("entry")
    );
}

#[test]
fn keeps_pages_within_what_a_phone_is_served() {
    assert!(decode(Method::ListChats, &json!({ "limit": 50 })).is_ok());
    assert_eq!(
        refused(Method::ListChats, json!({ "limit": 51 })),
        ApiError::invalid("limit")
    );
    let items = |limit: u32| json!({ "chat": chat(), "cursor": "c", "limit": limit });
    assert!(decode(Method::ChatItems, &items(50)).is_ok());
    assert_eq!(
        refused(Method::ChatItems, items(51)),
        ApiError::invalid("limit")
    );
}

#[test]
fn a_new_conversation_names_its_folder_by_id_and_confirms_full_access() {
    let start = |extra: Value| {
        let mut value = json!({ "account": INSTANCE, "folder": "f1", "key": "k", "text": "hi" });
        for (key, field) in extra.as_object().unwrap() {
            value[key] = field.clone();
        }
        value
    };
    for path in ["/etc", "~/Developer", "../x", ""] {
        assert_eq!(
            refused(Method::StartChat, start(json!({ "folder": path }))),
            ApiError::invalid("folder")
        );
    }
    assert_eq!(
        refused(Method::StartChat, start(json!({ "mode": "bypass" }))),
        ApiError::invalid("confirmDangerous")
    );
    let confirmed = start(json!({ "mode": "bypass", "confirmDangerous": true }));
    assert!(decode(Method::StartChat, &confirmed).is_ok());
    assert_eq!(
        refused(Method::StartChat, start(json!({ "mode": "yolo" }))),
        ApiError::unsupported("mode")
    );
    assert_eq!(
        refused(Method::StartChat, start(json!({ "text": " " }))),
        ApiError::invalid("text")
    );
    assert_eq!(
        refused(Method::StartChat, start(json!({ "images": ["../img"] }))),
        ApiError::invalid("images")
    );
    assert_eq!(
        refused(Method::StartChat, start(json!({ "model": "opus; rm" }))),
        ApiError::invalid("model")
    );
}

#[test]
fn an_upload_is_held_to_its_type_size_and_hash_form() {
    let begin = |media_type: &str, bytes: u64| json!({ "account": INSTANCE, "mediaType": media_type, "bytes": bytes });
    assert_eq!(
        refused(Method::BeginImage, begin("image/heic", 10)),
        ApiError::unsupported("mediaType")
    );
    assert_eq!(
        refused(Method::BeginImage, begin("image/png", 0)),
        ApiError::invalid("bytes")
    );
    assert_eq!(
        refused(Method::BeginImage, begin("image/png", 8 * 1024 * 1024 + 1)),
        ApiError::too_large("bytes", 8 * 1024 * 1024)
    );
    let part = |upload: &str, data: String, sha256: &str| json!({ "upload": upload, "offset": 0, "data": data, "sha256": sha256 });
    assert_eq!(
        refused(
            Method::ImagePart,
            part("u1", "AAAA".into(), &HASH.to_uppercase())
        ),
        ApiError::invalid("sha256")
    );
    assert_eq!(
        refused(Method::ImagePart, part("u1", "AAAA".into(), &HASH[1..])),
        ApiError::invalid("sha256")
    );
    assert_eq!(
        refused(Method::ImagePart, part("u/1", "AAAA".into(), HASH)),
        ApiError::invalid("upload")
    );
    // The base64 of one byte more than a part holds.
    let too_long = "A".repeat(174_768);
    assert_eq!(
        refused(Method::ImagePart, part("u1", too_long, HASH)),
        ApiError::too_large("data", 128 * 1024)
    );
}

#[test]
fn notification_preferences_take_known_kinds_and_a_language_tag() {
    let prefs = |language: &str, kinds: Value| json!({ "language": language, "isDetailed": true, "kinds": kinds });
    assert!(decode(Method::SetNotifications, &prefs("en", json!([]))).is_ok());
    for language in ["", "zh_TW", "en US", &"a".repeat(36)] {
        assert_eq!(
            refused(Method::SetNotifications, prefs(language, json!([]))),
            ApiError::invalid("language")
        );
    }
    assert_eq!(
        refused(Method::SetNotifications, prefs("en", json!(["digest"]))),
        ApiError::invalid("body")
    );
    let repeated = json!(["needsYou", "finished", "failed", "needsYou"]);
    assert_eq!(
        refused(Method::SetNotifications, prefs("en", repeated)),
        ApiError::invalid("kinds")
    );
}

#[test]
fn a_visible_conversation_is_named_soundly() {
    assert!(decode(Method::SetVisible, &json!({})).is_ok());
    let session = "ABCDEF01-2345-6789-ABCD-EF0123456789";
    let upper = json!({ "chat": { "instance": INSTANCE, "session": session } });
    assert_eq!(
        refused(Method::SetVisible, upper),
        ApiError::invalid("chat.session")
    );
}
