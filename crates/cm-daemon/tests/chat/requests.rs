//! What each client may ask: images for a later message, questions for the bridge and the
//! desktop's own state for the app alone, and fields new to the desktop only with `terminal`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::{Client, ConnectOptions};
use cm_proto::chat::{AddChatImage, ChatImageQuery, ChatRef, ImageType};
use cm_proto::{
    ApiError, ChatSendQuery, ChatSendState, ClientKind, ErrorCode, SendState, ViewerPlace, method,
};
use serde_json::{Value, json};

use crate::support::{Chats, eventually, next, snapshot, turn_end, turn_start};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0123456789abcdef";

fn add(chats: &Chats, data: &[u8], upload: Option<&str>, offset: u32) -> AddChatImage {
    AddChatImage {
        instance: chats.chat_instance(),
        data: STANDARD.encode(data),
        upload: upload.map(str::to_owned),
        offset: Some(offset),
        total: Some(PNG.len() as u32),
    }
}

fn is_unsupported(error: &ApiError) -> bool {
    error.code == ErrorCode::InvalidRequest
}

#[tokio::test]
async fn an_image_is_good_for_one_message() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let whole = AddChatImage {
        instance: chats.chat_instance(),
        data: STANDARD.encode(PNG),
        upload: None,
        offset: None,
        total: None,
    };
    let added = chats.app.call::<method::ChatAddImage>(whole).await.unwrap();
    assert_eq!(added.image.media_type, ImageType::Png);
    let send = json!({"kind": "send", "text": "look", "images": [added.id]});
    chats
        .command(&started.chat, "i1", send.clone(), None)
        .await
        .unwrap();
    assert_eq!(
        started.script.sent("delivered")[0]["bytes"],
        json!([PNG.len()])
    );
    let again = chats
        .command(&started.chat, "i2", send, None)
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::InvalidRequest, "used once");
    let chunk = chats
        .app
        .call::<method::ChatImageGet>(ChatImageQuery {
            chat: started.chat.clone(),
            image: added.id.clone(),
            offset: 0,
        })
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(chunk.data).unwrap(), PNG);

    // In parts: usable once whole, and checked then.
    let first = chats
        .app
        .call::<method::ChatAddImage>(add(&chats, &PNG[..10], None, 0))
        .await
        .unwrap();
    assert_eq!(first.next, Some(10));
    let last = chats
        .app
        .call::<method::ChatAddImage>(add(&chats, &PNG[10..], Some(&first.id), 10))
        .await
        .unwrap();
    assert_eq!((last.next, last.image.media_type), (None, ImageType::Png));
    let not_an_image = AddChatImage {
        data: STANDARD.encode(b"not an image"),
        total: None,
        ..add(&chats, PNG, None, 0)
    };
    let refused = chats
        .app
        .call::<method::ChatAddImage>(not_an_image)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    chats.stop().await;
}

#[tokio::test]
async fn the_app_alone_watches_asks_and_reads_the_desktop_state() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let chat = json!({"chat": started.chat});
    let desktop = chats
        .cli
        .call::<method::ChatDesktopGet>(serde_json::from_value(chat.clone()).unwrap())
        .await
        .unwrap_err();
    assert!(is_unsupported(&desktop));
    let models = chats
        .cli
        .call::<method::ChatSubSessionModelsGet>(serde_json::from_value(chat.clone()).unwrap())
        .await
        .unwrap_err();
    assert!(is_unsupported(&models));
    let switched = chats
        .cli
        .call::<method::ChatSubSessionsSwitch>(serde_json::from_value(chat.clone()).unwrap())
        .await
        .unwrap_err();
    assert!(is_unsupported(&switched));
    let command =
        json!({"chat": started.chat, "key": "d1", "action": {"kind": "stopTask", "task": "t1"}});
    let refused = chats
        .cli
        .call::<method::ChatDesktopCommandSend>(serde_json::from_value(command.clone()).unwrap())
        .await
        .unwrap_err();
    assert!(is_unsupported(&refused));
    let question = json!({"chat": started.chat, "question": {"type": "list_files", "query": "main", "limit": 5}});
    let asked = chats
        .cli
        .call::<method::ChatAsk>(serde_json::from_value(question.clone()).unwrap())
        .await
        .unwrap_err();
    assert!(is_unsupported(&asked));
    let cli = ConnectOptions::existing(ClientKind::Cli, chats.daemon.paths.socket());
    let params = cm_proto::WatchChat {
        chat: started.chat.clone(),
        epoch: None,
        after: None,
        viewer: cm_proto::DesktopViewer {
            window: "main".into(),
            place: ViewerPlace::Tab,
        },
    };
    let watched = cm_client::watch_chat(&cli, params).await;
    assert!(matches!(watched, Err(error) if is_unsupported(&error)));

    // The app: the desktop's state, its commands once per key, and a question answered.
    let shown = chats
        .app
        .call::<method::ChatDesktopGet>(serde_json::from_value(chat).unwrap())
        .await
        .unwrap();
    assert_eq!(shown.chat, started.chat);
    for _ in 0..2 {
        chats
            .app
            .call::<method::ChatDesktopCommandSend>(
                serde_json::from_value(command.clone()).unwrap(),
            )
            .await
            .unwrap();
    }
    assert_eq!(started.script.sent("desktop").len(), 1, "once per key");
    let app = chats.app_client().await;
    let answer = tokio::spawn(async move {
        app.call::<method::ChatAsk>(serde_json::from_value(question).unwrap())
            .await
    });
    let mut request_id = String::new();
    eventually(|| {
        let sent = started.script.sent("list_files");
        if let Some(id) = sent.first().and_then(|line| line["requestId"].as_str()) {
            request_id = id.to_owned();
        }
        let is_sent = !request_id.is_empty();
        async move { is_sent }
    })
    .await;
    started.script.answer(
        &request_id,
        json!({"type": "files", "entries": [{"path": "src/main.rs", "isDir": false}], "isPartial": false}),
    );
    let replies = answer.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["type"], "files");
    chats.stop().await;
}

/// What `client` is told of the message that went under `key`.
async fn send_state(client: &Client, chat: &ChatRef, key: &str) -> Result<ChatSendState, ApiError> {
    let query = ChatSendQuery {
        chat: chat.clone(),
        key: key.into(),
    };
    client.call::<method::ChatSendStateGet>(query).await
}

#[tokio::test]
async fn what_became_of_a_message_is_told_by_its_key_to_the_app_alone() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let chat = &started.chat;
    let refused = send_state(&chats.cli, chat, "s1").await.unwrap_err();
    assert!(is_unsupported(&refused));
    let not_a_key = send_state(&chats.app, chat, "s 1").await.unwrap_err();
    assert_eq!(not_a_key.code, ErrorCode::InvalidRequest);

    let mut watch = chats.watch(chat, "main", ViewerPlace::Tab).await;
    let epoch = snapshot(&next(&mut watch).await).epoch.clone();
    let told = async |key: &str| {
        let told = send_state(&chats.app, chat, key).await.unwrap();
        assert_eq!(told.epoch, epoch, "the log the window watches");
        told.state
    };
    assert_eq!(told("s1").await, SendState::Unknown);
    started.script.lines([turn_start("t1")]);
    for key in ["s1", "s2"] {
        let send = json!({"kind": "send", "text": "then this"});
        chats.command(chat, key, send, None).await.unwrap();
        assert_eq!(told(key).await, SendState::Waiting);
    }
    // Taken back from another window, or a phone.
    let unqueue = json!({"kind": "unqueue", "entry": "s1"});
    chats.command(chat, "u1", unqueue, None).await.unwrap();
    assert_eq!(told("s1").await, SendState::Withdrawn);
    started.script.lines([turn_end("t1")]);
    eventually(|| async { told("s2").await == SendState::Taken }).await;
    chats.stop().await;
}

#[tokio::test]
async fn fields_new_to_the_desktop_need_the_terminal_capability() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let hello =
        json!({"protocol": 1, "capabilities": ["images", "queue", "terminal", "slashCommands"]});
    let answer = chats
        .cli
        .call::<method::ChatGreet>(serde_json::from_value(hello).unwrap())
        .await
        .unwrap();
    let granted: Vec<Value> = answer
        .capabilities
        .iter()
        .map(|capability| serde_json::to_value(capability).unwrap())
        .collect();
    assert_eq!(
        granted,
        [json!("images"), json!("queue")],
        "only what it may have"
    );
    let named = json!({"chat": started.chat, "key": "v1", "action": {"kind": "stop"}, "viewer": "main:tab"});
    let refused = chats
        .cli
        .call::<method::ChatCommandSend>(serde_json::from_value(named).unwrap())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("unsupported")
    );
    let slash =
        json!({"chat": started.chat, "key": "v2", "action": {"kind": "send", "text": "/clear"}});
    let refused = chats
        .cli
        .call::<method::ChatCommandSend>(serde_json::from_value(slash).unwrap())
        .await
        .unwrap_err();
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("unsupported")
    );
    let tab = json!({
        "instance": chats.chat_instance(), "folder": chats.folder(), "key": "v3", "text": "",
        "host": chats.host().await,
    });
    let refused = chats
        .cli
        .call::<method::ChatStart>(serde_json::from_value(tab).unwrap())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);

    // The app's own connection names its window's place.
    let fine = json!({"kind": "send", "text": "hello"});
    chats
        .command(&started.chat, "v4", fine, Some("main:tab"))
        .await
        .unwrap();
    chats.stop().await;
}

impl Chats {
    async fn app_client(&self) -> Client {
        Client::connect(&crate::support::app_options(&self.daemon))
            .await
            .unwrap()
    }
}
