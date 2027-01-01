//! The wire protocol as seen by a raw client.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::Provider;
use cm_proto::{
    ChatHost, ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, Hello, PROTOCOL_VERSION,
    Request, Response, ServerHello, ServerMessage,
};
use common::{TestDaemon, project_dir, ready_instance, share};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::json;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

const OF_ANTIGRAVITY: &str = "11111111-1111-4111-8111-111111111111";

async fn connect(daemon: &TestDaemon, protocol: u32) -> (Connection, ServerHello) {
    let hello = ClientHello::Hello(Hello {
        protocol,
        version: "9.9.9".into(),
        ..Hello::new(ClientKind::Cli)
    });
    greet(daemon, &hello).await
}

async fn greet(daemon: &TestDaemon, hello: &impl Serialize) -> (Connection, ServerHello) {
    let stream = UnixStream::connect(daemon.paths.socket()).await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    connection
        .send(Frame::control(hello).unwrap())
        .await
        .unwrap();
    let reply = connection.next().await.unwrap().unwrap();
    let reply = reply.decode_control::<ServerHello>().unwrap().unwrap();
    (connection, reply)
}

async fn request(
    connection: &mut Connection,
    id: u32,
    method: &str,
    params: serde_json::Value,
) -> Response {
    let request = Request {
        id,
        method: method.into(),
        params,
    };
    connection
        .send(Frame::control(&request).unwrap())
        .await
        .unwrap();
    loop {
        let frame = connection.next().await.unwrap().unwrap();
        if let ServerMessage::Response(response) =
            frame.decode_control::<ServerMessage>().unwrap().unwrap()
        {
            return response;
        }
    }
}

#[tokio::test]
async fn rejects_unknown_methods_and_bad_parameters_by_id() {
    let daemon = TestDaemon::start().await;
    let (mut connection, reply) = connect(&daemon, PROTOCOL_VERSION).await;
    assert!(matches!(reply, ServerHello::Welcome(_)));

    let unknown = request(&mut connection, 7, "instance.explode", json!({})).await;
    assert_eq!(unknown.id, 7);
    assert_eq!(
        unknown.into_result().unwrap_err().code,
        ErrorCode::InvalidRequest
    );

    let bad = request(&mut connection, 8, "instance.start", json!({"wait": "yes"})).await;
    assert_eq!(bad.id, 8);
    assert_eq!(
        bad.into_result().unwrap_err().code,
        ErrorCode::InvalidRequest
    );

    let stream_method = request(&mut connection, 9, "terminal.attach", json!({})).await;
    assert_eq!(
        stream_method.into_result().unwrap_err().code,
        ErrorCode::InvalidRequest
    );

    let fine = request(&mut connection, 10, "system.status", json!(null)).await;
    assert!(fine.into_result().is_ok());
    daemon.stop().await;
}

fn hello_before_antigravity() -> serde_json::Value {
    json!({"hello": {"protocol": PROTOCOL_VERSION, "client": "gui", "version": "0.1.73"}})
}

/// A window from before Antigravity reads nothing of a list with one of its tabs.
#[tokio::test]
async fn a_window_is_told_of_the_tabs_it_can_read() {
    let daemon = TestDaemon::start().await;
    let account = ready_instance(&daemon.client().await, "Work")
        .await
        .instance
        .id;
    let data = daemon.paths.data_dir();
    let mut tabs = Vec::new();
    for provider in Provider::ALL {
        let tab = cm_daemon::testing::keep_tab(data, account, provider).await;
        tabs.push(tab.unwrap());
    }
    let [claudes, codexs, antigravitys] = &tabs[..] else {
        panic!("{tabs:?}");
    };
    let older = hello_before_antigravity();
    let now = json!(ClientHello::Hello(Hello::new(ClientKind::Gui)));
    for (hello, known) in [
        (older, vec![claudes, codexs]),
        (now, vec![claudes, codexs, antigravitys]),
    ] {
        let (mut connection, reply) = greet(&daemon, &hello).await;
        assert!(matches!(reply, ServerHello::Welcome(_)), "{reply:?}");
        let listed = request(&mut connection, 1, "chatHost.list", json!({})).await;
        let listed: Vec<ChatHost> = serde_json::from_value(listed.into_result().unwrap()).unwrap();
        let told: Vec<&String> = listed.iter().map(|host| &host.id).collect();
        assert_eq!(told, known, "{hello}");
    }
    daemon.stop().await;
}

/// By an id it still has from somewhere: nothing of the conversation reaches it.
#[tokio::test]
async fn a_window_opens_no_conversation_it_cannot_read() {
    let daemon = TestDaemon::start().await;
    let account = ready_instance(&daemon.client().await, "Work")
        .await
        .instance
        .id;
    let mut store = cm_store::Store::open(&daemon.paths.state_db()).unwrap();
    let mut with_agy = store.instance(account).unwrap().unwrap();
    with_agy.has_antigravity = true;
    store.update_instance(&with_agy).unwrap();
    let noted = cm_store::ProviderConversation {
        conversation: OF_ANTIGRAVITY.into(),
        provider: Provider::Antigravity,
        cwd: "/Users/me/app".into(),
        title: None,
        preview: Some("Fix the login page".into()),
        is_headless: false,
        created_at: jiff::Timestamp::UNIX_EPOCH,
        updated_at: jiff::Timestamp::UNIX_EPOCH,
    };
    store.note_provider_conversation(account, &noted).unwrap();
    let data = daemon.paths.data_dir();
    let tab = async |provider| {
        let made = cm_daemon::testing::keep_tab(data, account, provider).await;
        json!({"host": made.unwrap(), "role": "terminal"})
    };
    let watch = |session: &str| {
        json!({"chat": {"instance": account, "session": session},
               "viewer": {"window": "main", "place": "tab"}})
    };
    let theirs = [
        ("chatHost.attach", tab(Provider::Antigravity).await),
        ("chat.watch", watch(OF_ANTIGRAVITY)),
    ];
    let others = [
        ("chatHost.attach", tab(Provider::Codex).await),
        ("chat.watch", watch("22222222-2222-4222-8222-222222222222")),
    ];
    let now = json!(ClientHello::Hello(Hello::new(ClientKind::Gui)));
    let open = async |hello: &serde_json::Value, (method, params): &(&str, serde_json::Value)| {
        let (mut stream, _) = greet(&daemon, hello).await;
        let answer = request(&mut stream, 1, method, params.clone()).await;
        answer.into_result().map_err(|error| error.code)
    };
    let older = hello_before_antigravity();
    for asked in &theirs {
        let refused = open(&older, asked).await;
        assert_eq!(refused, Err(ErrorCode::Unavailable), "{asked:?}");
        let read = open(&now, asked).await;
        assert_ne!(read, Err(ErrorCode::Unavailable), "{asked:?}");
    }
    for asked in &others {
        let (then, now) = (open(&older, asked).await, open(&now, asked).await);
        let codes = (then.map(drop), now.map(drop));
        assert_eq!(codes.0, codes.1, "{asked:?}");
        assert_ne!(codes.0, Err(ErrorCode::Unavailable), "{asked:?}");
    }
    daemon.stop().await;
}

/// It leaves out whom the new tab is with, as for Claude, and would get one it could never close.
#[tokio::test]
async fn a_window_gets_no_tab_it_cannot_read() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let account = ready_instance(&client, "Work").await.instance.id;
    let project = project_dir();
    share(&client, project.path(), account).await;
    let mut store = cm_store::Store::open(&daemon.paths.state_db()).unwrap();
    let mut alone = store.instance(account).unwrap().unwrap();
    (alone.has_claude, alone.has_antigravity) = (false, true);
    store.update_instance(&alone).unwrap();
    let new = json!({"instance": "Work", "cwd": project.path(), "record": {"v": 1}});

    let (mut older, _) = greet(&daemon, &hello_before_antigravity()).await;
    let refused = request(&mut older, 1, "chatHost.create", new.clone()).await;
    let refused = refused.into_result().unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderMissing);
    assert_eq!(refused.params["provider"], "Claude");

    let (mut now, _) = connect(&daemon, PROTOCOL_VERSION).await;
    let listed = request(&mut now, 1, "chatHost.list", json!({})).await;
    assert_eq!(listed.into_result().unwrap(), json!([]));
    let made = request(&mut now, 2, "chatHost.create", new).await;
    assert_eq!(made.into_result().unwrap()["provider"], "antigravity");
    daemon.stop().await;
}

#[tokio::test]
async fn an_idle_daemon_of_another_version_can_be_replaced() {
    let mut daemon = TestDaemon::start().await;
    let (mut connection, reply) = connect(&daemon, PROTOCOL_VERSION + 1).await;
    let ServerHello::Mismatch(mismatch) = reply else {
        panic!("expected a mismatch");
    };
    assert_eq!(mismatch.protocol, PROTOCOL_VERSION);
    assert!(!mismatch.busy);
    let response = request(
        &mut connection,
        1,
        "system.shutdown",
        json!({"force": true}),
    )
    .await;
    assert!(response.into_result().is_ok());
    daemon.wait().await;
}

#[tokio::test]
async fn a_busy_daemon_of_another_version_says_so() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;
    client
        .call::<cm_proto::method::InstanceStart>(cm_proto::StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let (mut connection, reply) = connect(&daemon, PROTOCOL_VERSION + 1).await;
    let ServerHello::Mismatch(mismatch) = reply else {
        panic!("expected a mismatch");
    };
    assert!(mismatch.busy);
    let response = request(
        &mut connection,
        1,
        "system.shutdown",
        json!({"force": false}),
    )
    .await;
    assert_eq!(response.into_result().unwrap_err().code, ErrorCode::Busy);
    daemon.stop().await;
}

#[tokio::test]
async fn clients_must_say_hello_first() {
    let daemon = TestDaemon::start().await;
    let stream = UnixStream::connect(daemon.paths.socket()).await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let request = Request {
        id: 1,
        method: "system.status".into(),
        params: json!(null),
    };
    connection
        .send(Frame::control(&request).unwrap())
        .await
        .unwrap();
    assert!(connection.next().await.is_none(), "the daemon hangs up");
    daemon.stop().await;
}

#[tokio::test]
async fn the_socket_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = TestDaemon::start().await;
    let mode = std::fs::metadata(daemon.paths.socket())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    daemon.stop().await;
}
