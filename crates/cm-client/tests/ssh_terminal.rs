//! The SSH server terminal stream against a scripted daemon.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use bytes::Bytes;
use cm_client::{ConnectOptions, SessionEvent, attach_ssh_terminal};
use cm_model::{Language, Profile, SshServerId};
use cm_proto::{
    ApiError, ClientHello, ClientKind, ErrorCode, ExitStatus, Frame, FrameCodec, OpenSshTerminal,
    PROTOCOL_VERSION, Request, Response, ServerHello, StreamCommand, StreamEvent, TtySize, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

async fn accept_and_greet(listener: &UnixListener) -> Connection {
    let (stream, _) = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    hello.decode_control::<ClientHello>().unwrap().unwrap();
    let welcome = ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: "0.1.0".into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    });
    send(&mut connection, &welcome).await;
    connection
}

async fn send(connection: &mut Connection, message: &impl serde::Serialize) {
    connection
        .send(Frame::control(message).unwrap())
        .await
        .unwrap();
}

async fn next_frame(connection: &mut Connection) -> Frame {
    connection.next().await.unwrap().unwrap()
}

async fn next_command(connection: &mut Connection) -> StreamCommand {
    let frame = next_frame(connection).await;
    frame.decode_control::<StreamCommand>().unwrap().unwrap()
}

/// Answers the stream request with `answer` once it has checked the parameters.
async fn open(
    listener: &UnixListener,
    server: SshServerId,
    answer: Result<(), ApiError>,
) -> Connection {
    let mut connection = accept_and_greet(listener).await;
    let frame = next_frame(&mut connection).await;
    let request = frame.decode_control::<Request>().unwrap().unwrap();
    assert_eq!(request.method, "sshServer.terminal");
    let params: OpenSshTerminal = serde_json::from_value(request.params).unwrap();
    assert_eq!(
        params,
        OpenSshTerminal {
            server,
            tty: TtySize {
                cols: 120,
                rows: 40
            },
        }
    );
    let response = Response::new(request.id, answer.map(|()| json!({})));
    send(&mut connection, &response).await;
    connection
}

fn params(server: SshServerId) -> OpenSshTerminal {
    OpenSshTerminal {
        server,
        tty: TtySize {
            cols: 120,
            rows: 40,
        },
    }
}

#[tokio::test]
async fn bytes_and_controls_travel_as_on_an_account_terminal() {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = SshServerId::generate();
    let daemon = tokio::spawn(async move {
        let mut connection = open(&listener, server, Ok(())).await;
        send(&mut connection, &StreamEvent::Ready {}).await;
        connection
            .send(Frame::Data(Bytes::from_static(b"$ ")))
            .await
            .unwrap();
        assert_eq!(
            next_frame(&mut connection).await,
            Frame::Data(Bytes::from_static(b"ls\r"))
        );
        assert!(matches!(
            next_command(&mut connection).await,
            StreamCommand::Resize(TtySize { cols: 80, rows: 24 })
        ));
        assert!(matches!(
            next_command(&mut connection).await,
            StreamCommand::Eof {}
        ));
        send(&mut connection, &StreamEvent::Exit(ExitStatus::Code(0))).await;
        assert!(matches!(
            next_command(&mut connection).await,
            StreamCommand::Close {}
        ));
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let mut session = attach_ssh_terminal(&options, params(server)).await.unwrap();
    assert_eq!(session.id(), None, "the daemon names no account session");
    assert_eq!(session.next_event().await, Some(SessionEvent::Ready));
    assert_eq!(
        session.next_event().await,
        Some(SessionEvent::Stdout(Bytes::from_static(b"$ ")))
    );
    let control = session.control();
    control
        .send_input(Bytes::from_static(b"ls\r"))
        .await
        .unwrap();
    control.resize(80, 24).await.unwrap();
    control.eof().await.unwrap();
    assert_eq!(
        session.next_event().await,
        Some(SessionEvent::Exit(ExitStatus::Code(0)))
    );
    assert_eq!(session.next_event().await, None);
    control.close().await.unwrap();
    daemon.await.unwrap();
}

#[tokio::test]
async fn a_refusal_before_the_shell_starts_comes_back_from_the_call() {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = SshServerId::generate();
    let daemon = tokio::spawn(async move {
        let refusal = ApiError::new(ErrorCode::SshHostKeyChanged, "the host key changed");
        open(&listener, server, Err(refusal)).await
    });
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let error = attach_ssh_terminal(&options, params(server))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::SshHostKeyChanged);
    drop(daemon.await.unwrap());
}
