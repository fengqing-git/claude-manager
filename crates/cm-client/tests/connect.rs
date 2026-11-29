//! Connection behavior against scripted daemons that speak the wire protocol.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::{Client, ConnectOptions, Replace};
use cm_model::{Language, Profile};
use cm_proto::method;
use cm_proto::{
    ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, Mismatch, PROTOCOL_VERSION, Request,
    Response, ServerHello, ShutdownParams, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

fn welcome() -> ServerHello {
    ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: "0.1.0".into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::ZhTw,
        outdated: false,
        busy: false,
        login: None,
    })
}

/// A daemon an update left running the old program.
fn outdated(busy: bool) -> ServerHello {
    ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: "0.1.0".into(),
        pid: 1111,
        profile: Profile::Dev,
        language: Language::ZhTw,
        outdated: true,
        busy,
        login: None,
    })
}

fn mismatch(busy: bool) -> ServerHello {
    ServerHello::Mismatch(Mismatch {
        protocol: PROTOCOL_VERSION + 1,
        daemon_version: "9.0.0".into(),
        busy,
    })
}

/// Accepts one connection, reads the hello, and answers with `reply`.
async fn accept_and_greet(listener: &UnixListener, reply: &ServerHello) -> Connection {
    let (stream, _) = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    let ClientHello::Hello(hello) = hello.decode_control::<ClientHello>().unwrap().unwrap();
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    assert_eq!(hello.client, ClientKind::Cli);
    connection
        .send(Frame::control(reply).unwrap())
        .await
        .unwrap();
    connection
}

async fn next_request(connection: &mut Connection) -> Request {
    let frame = connection.next().await.unwrap().unwrap();
    frame.decode_control::<Request>().unwrap().unwrap()
}

fn socket_in(dir: &TempDir) -> PathBuf {
    dir.path().join("cm.sock")
}

#[tokio::test]
async fn calls_are_answered_by_id() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener, &welcome()).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "prefs.get");
        let response = Response::new(request.id, Ok(json!({"language": "en"})));
        connection
            .send(Frame::control(&response).unwrap())
            .await
            .unwrap();
        connection
    });
    let client = Client::connect(&ConnectOptions::existing(ClientKind::Cli, socket))
        .await
        .unwrap();
    assert_eq!(client.welcome().language, Language::ZhTw);
    let preferences = client.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(preferences.language, cm_model::LanguagePreference::En);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn a_lost_connection_fails_pending_calls() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener, &welcome()).await;
        next_request(&mut connection).await;
        // Hang up without answering.
    });
    let client = Client::connect(&ConnectOptions::existing(ClientKind::Cli, socket))
        .await
        .unwrap();
    let error = client.call::<method::SystemStatus>(()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Disconnected);
    server.await.unwrap();
}

#[tokio::test]
async fn a_busy_daemon_of_another_version_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move { accept_and_greet(&listener, &mismatch(true)).await });
    let options = ConnectOptions {
        daemon_program: Some(PathBuf::from("/usr/bin/true")),
        replace: Replace::WhenIdle,
        ..ConnectOptions::existing(ClientKind::Cli, socket)
    };
    let error = match Client::connect(&options).await {
        Ok(_) => panic!("a busy daemon must not be replaced"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::IncompatibleVersion);
    assert_eq!(error.param("daemonVersion"), Some("9.0.0"));
    drop(server.await.unwrap());
}

/// A launcher that does nothing; the test plays the new daemon itself.
fn idle_launcher(dir: &TempDir) -> PathBuf {
    let script = dir.path().join("launch");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

/// Plays a daemon greeting with `greeting` that is asked to stop, then the new daemon.
fn replaced_daemon(socket: &Path, greeting: ServerHello) -> tokio::task::JoinHandle<Connection> {
    let listener = UnixListener::bind(socket).unwrap();
    let path = socket.to_owned();
    tokio::spawn(async move {
        let mut old = accept_and_greet(&listener, &greeting).await;
        let request = next_request(&mut old).await;
        assert_eq!(request.method, "system.shutdown");
        let params: ShutdownParams = serde_json::from_value(request.params).unwrap();
        assert!(params.force);
        let response = Response::new(request.id, Ok(json!(null)));
        old.send(Frame::control(&response).unwrap()).await.unwrap();
        drop(old);
        drop(listener);
        std::fs::remove_file(&path).unwrap();

        tokio::time::sleep(Duration::from_millis(200)).await;
        let listener = UnixListener::bind(&path).unwrap();
        accept_and_greet(&listener, &welcome()).await
    })
}

fn launching(dir: &TempDir, socket: PathBuf, replace: Replace) -> ConnectOptions {
    ConnectOptions {
        daemon_program: Some(idle_launcher(dir)),
        replace,
        ..ConnectOptions::existing(ClientKind::Cli, socket)
    }
}

#[tokio::test]
async fn an_idle_daemon_of_another_version_is_replaced() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let server = replaced_daemon(&socket, mismatch(false));
    let options = launching(&dir, socket, Replace::WhenIdle);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 4242);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn an_idle_daemon_an_update_left_behind_is_replaced() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let server = replaced_daemon(&socket, outdated(false));
    let options = launching(&dir, socket, Replace::WhenIdle);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 4242);
    assert!(!client.welcome().outdated);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn the_command_line_keeps_using_an_outdated_daemon_that_runs_accounts() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move { accept_and_greet(&listener, &outdated(true)).await });
    let options = launching(&dir, socket, Replace::WhenIdle);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 1111);
    assert!(client.welcome().outdated && client.welcome().busy);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn the_app_replaces_an_outdated_daemon_even_while_accounts_run() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let server = replaced_daemon(&socket, outdated(true));
    let options = launching(&dir, socket, Replace::Always);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 4242);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn the_app_replaces_a_busy_daemon_of_another_version() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let server = replaced_daemon(&socket, mismatch(true));
    let options = launching(&dir, socket, Replace::Always);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 4242);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn a_client_that_never_replaces_uses_an_outdated_daemon() {
    let dir = TempDir::new().unwrap();
    let socket = socket_in(&dir);
    let listener = UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move { accept_and_greet(&listener, &outdated(false)).await });
    let options = launching(&dir, socket, Replace::Never);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 1111);
    drop(server.await.unwrap());
}

#[tokio::test]
async fn without_a_daemon_or_launcher_the_connection_fails() {
    let dir = TempDir::new().unwrap();
    let options = ConnectOptions::existing(ClientKind::Cli, socket_in(&dir));
    let error = match Client::connect(&options).await {
        Ok(_) => panic!("nothing is listening"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::Disconnected);
}

#[tokio::test]
async fn a_daemon_that_never_starts_times_out() {
    let dir = TempDir::new().unwrap();
    let options = ConnectOptions {
        daemon_program: Some(idle_launcher(&dir)),
        start_timeout: Duration::from_millis(300),
        ..ConnectOptions::existing(ClientKind::Cli, socket_in(&dir))
    };
    let error = match Client::connect(&options).await {
        Ok(_) => panic!("nothing is listening"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::Disconnected);
    assert!(Path::new(&options.socket).parent().unwrap().exists());
}
