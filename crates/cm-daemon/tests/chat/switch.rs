//! Whether tabs that start now run on the daemon's engine: the person's preference, then the
//! server's word in the update check's `disabledFeatures`, which can only turn it off and is
//! kept across a restart and a failed check, then the build's default.

use cm_client::Client;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::prefer_chat_engine;
use cm_model::{ChatEnginePreference, ChatEngineReason};
use cm_proto::chat::StartChat;
use cm_proto::{ChatEngineSwitch, ErrorCode, method};
use serde_json::json;

use crate::common::fast_timing;
use crate::common::membership::{self, EMAIL};
use crate::support::{Chats, shared};

async fn engine(client: &Client) -> ChatEngineSwitch {
    let hello = serde_json::from_value(json!({"protocol": 1, "capabilities": []})).unwrap();
    client
        .call::<method::ChatGreet>(hello)
        .await
        .unwrap()
        .engine
        .unwrap()
}

fn switch(is_on: bool, reason: ChatEngineReason) -> ChatEngineSwitch {
    ChatEngineSwitch {
        is_on,
        reason: Some(reason),
    }
}

async fn check(client: &Client) {
    client.call::<method::UpdateCheck>(()).await.unwrap();
}

/// What `chat.hello` says once the daemon heard the last answer.
async fn expect(client: &Client, wanted: ChatEngineSwitch, why: &str) {
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    loop {
        let now = engine(client).await;
        if now == wanted {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "{why}: {now:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_preference_then_the_server_then_the_build_decide() {
    let _gate = shared().await;
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    membership::sign_in(&daemon.client().await, &server, EMAIL).await;
    let data = daemon.paths.data_dir().to_owned();
    let chats = Chats::on(daemon).await;
    let client = &chats.cli;
    use ChatEngineReason::{Build, Preference, Server};
    expect(client, switch(true, Build), "development builds").await;

    server.set_disabled_features(Some(json!({"somethingElse": {}})));
    check(client).await;
    expect(client, switch(true, Build), "names it does not know").await;

    server.set_disabled_features(Some(json!({"chatEngine": {"reason": "暫停中"}})));
    check(client).await;
    expect(client, switch(false, Server), "").await;
    prefer_chat_engine(&data, ChatEnginePreference::Daemon).unwrap();
    expect(
        client,
        switch(false, Server),
        "the server can take it away even from the person who chose it",
    )
    .await;
    let host = chats.host().await;
    let start: StartChat = serde_json::from_value(json!({
        "instance": chats.chat_instance(), "folder": chats.folder(), "key": "k1", "text": "",
        "host": host,
    }))
    .unwrap();
    let refused = chats
        .app
        .call::<method::ChatStart>(start.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("enginePaused"),
        "told apart from what the daemon does not take"
    );
    prefer_chat_engine(&data, ChatEnginePreference::App).unwrap();
    expect(client, switch(false, Preference), "").await;
    let refused = chats
        .app
        .call::<method::ChatStart>(start)
        .await
        .unwrap_err();
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("engineOff"),
        "the person's own choice, which Settings can turn on"
    );

    // A failed check changes nothing, and neither does a restart.
    prefer_chat_engine(&data, ChatEnginePreference::Daemon).unwrap();
    server.set_unreachable(true);
    client.call::<method::UpdateCheck>(()).await.ok();
    expect(client, switch(false, Server), "").await;
    let Chats {
        daemon, cli, app, ..
    } = chats;
    drop((cli, app));
    let dir = daemon.stop().await;
    let daemon = membership::daemon_in(dir, &server, fast_timing()).await;
    let client = daemon.client().await;
    expect(&client, switch(false, Server), "kept on disk").await;

    // The server allows it again: the person's choice holds once more.
    server.set_unreachable(false);
    server.set_disabled_features(None);
    check(&client).await;
    expect(&client, switch(true, Build), "").await;
    prefer_chat_engine(daemon.paths.data_dir(), ChatEnginePreference::Daemon).unwrap();
    expect(&client, switch(true, Preference), "").await;
    drop(client);
    daemon.stop().await;
}
