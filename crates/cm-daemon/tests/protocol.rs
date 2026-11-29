//! The wire protocol as seen by a raw client.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::{
    ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, Hello, PROTOCOL_VERSION, Request,
    Response, ServerHello, ServerMessage,
};
use common::{TestDaemon, ready_instance};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

async fn connect(daemon: &TestDaemon, protocol: u32) -> (Connection, ServerHello) {
    let stream = UnixStream::connect(daemon.paths.socket()).await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = ClientHello::Hello(Hello {
        protocol,
        client: ClientKind::Cli,
        version: "9.9.9".into(),
    });
    connection
        .send(Frame::control(&hello).unwrap())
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
