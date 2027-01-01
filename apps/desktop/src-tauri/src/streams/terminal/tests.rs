//! How the shell lets go of terminal sessions, against a scripted daemon: a session held for
//! a chat host outlives the window's page, and ends only when the window closes it.

use std::sync::Arc;

use cm_model::{Language, Profile, SessionId};
use cm_platform::ipc::{Listener, Stream as IpcStream};
use cm_proto::{
    AttachParams, ChatHostDetachReason, ChatHostReplay, ChatHostSlot, ClientHello, ClientKind,
    Frame, FrameCodec, PROTOCOL_VERSION, Request, Response, ServerHello, StreamCommand,
    TerminalEnv, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_util::codec::Framed;

use super::*;

type Connection = Framed<IpcStream, FrameCodec>;

/// A message the window got.
#[derive(Debug, PartialEq)]
enum Shown {
    Message(Value),
    Output(Vec<u8>),
}

/// A window's Channel, and what reaches it.
fn window() -> (Channel<InvokeResponseBody>, mpsc::UnboundedReceiver<Shown>) {
    let (shown, window) = mpsc::unbounded_channel();
    let channel = Channel::new(move |body| {
        let message = match body {
            InvokeResponseBody::Json(json) => {
                Shown::Message(serde_json::from_str(&json).expect("the shell sends JSON"))
            }
            InvokeResponseBody::Raw(bytes) => Shown::Output(bytes),
        };
        let _ = shown.send(message);
        Ok(())
    });
    (channel, window)
}

struct Daemon {
    _dir: tempfile::TempDir,
    listener: Arc<Listener>,
    options: ConnectOptions,
}

fn daemon() -> Daemon {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    Daemon {
        _dir: dir,
        listener: Arc::new(listener),
        options: ConnectOptions::existing(ClientKind::Gui, socket),
    }
}

/// Accepts the stream's connection, greets it and reads its request.
async fn accept(listener: &Listener) -> (Connection, Request) {
    let stream = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    let ClientHello::Hello(_) = hello.decode_control::<ClientHello>().unwrap().unwrap();
    let welcome = ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: cm_proto::VERSION.into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    });
    send(&mut connection, &welcome).await;
    let frame = connection.next().await.unwrap().unwrap();
    let request = frame.decode_control::<Request>().unwrap().unwrap();
    (connection, request)
}

async fn send(connection: &mut Connection, message: &impl serde::Serialize) {
    connection
        .send(Frame::control(message).unwrap())
        .await
        .unwrap();
}

/// The next frame the shell sends; `None` once it hung up.
async fn heard(connection: &mut Connection) -> Option<Frame> {
    let frame = tokio::time::timeout(Duration::from_secs(10), connection.next())
        .await
        .expect("the shell says something or hangs up");
    frame.and_then(Result::ok)
}

async fn shown(window: &mut mpsc::UnboundedReceiver<Shown>) -> Shown {
    tokio::time::timeout(Duration::from_secs(10), window.recv())
        .await
        .expect("the window gets a message")
        .expect("the stream is still open")
}

fn bridge() -> AttachParams {
    AttachParams {
        instance: "work".into(),
        program: Program::Shell {
            argv: Some(vec!["python3".into(), "-I".into()]),
        },
        cwd: "/Users/me/app".into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: String::new(),
        clipboard: false,
        sub_session: false,
    }
}

/// Opens `params` through the shell; the daemon answers and says the session is ready.
async fn started(
    daemon: &Daemon,
    terminals: &Terminals,
    params: AttachTerminal,
) -> (u32, Connection, mpsc::UnboundedReceiver<Shown>) {
    let (channel, mut window) = window();
    let target = Target::Account(Box::new(params));
    let handle = terminals
        .open("main", daemon.options.clone(), target, channel)
        .unwrap();
    let (mut connection, request) = accept(&daemon.listener).await;
    assert_eq!(request.method, "terminal.attach");
    let answer = json!({"sessionId": SessionId::generate()});
    send(&mut connection, &Response::new(request.id, Ok(answer))).await;
    send(&mut connection, &StreamEvent::Ready {}).await;
    assert_eq!(
        shown(&mut window).await,
        Shown::Message(json!({"ready": {}}))
    );
    (handle, connection, window)
}

fn held(role: ChatHostRole) -> AttachTerminal {
    AttachTerminal {
        session: bridge(),
        host: Some(ChatHostSlot {
            id: "h1".into(),
            role,
        }),
        stops_work: false,
    }
}

#[tokio::test]
async fn a_reloading_page_only_hangs_up_on_a_held_session() {
    let daemon = daemon();
    let terminals = Terminals::new();
    let (channel, mut window) = window();
    let target = Target::Held(AttachChatHost {
        host: "h1".into(),
        role: ChatHostRole::Terminal,
        after: Some(3),
    });
    terminals
        .open("main", daemon.options.clone(), target, channel)
        .unwrap();
    let (mut connection, request) = accept(&daemon.listener).await;
    assert_eq!(request.method, "chatHost.attach");
    assert_eq!(
        request.params,
        json!({"host": "h1", "role": "terminal", "after": 3})
    );
    send(&mut connection, &Response::new(request.id, Ok(json!({})))).await;
    let replay = ChatHostReplay {
        from: 3,
        next: 5,
        snapshot: 0,
    };
    send(&mut connection, &StreamEvent::Replay(replay)).await;
    connection
        .send(Frame::Data(Bytes::from_static(b"$ ")))
        .await
        .unwrap();
    send(&mut connection, &StreamEvent::Live { next: 5 }).await;
    assert_eq!(
        shown(&mut window).await,
        Shown::Message(json!({"replay": {"from": 3, "next": 5, "snapshot": 0}}))
    );
    assert_eq!(shown(&mut window).await, Shown::Output(b"$ ".to_vec()));
    assert_eq!(
        shown(&mut window).await,
        Shown::Message(json!({"live": {"next": 5}}))
    );

    assert_eq!(terminals.close_owned_by("main"), 1);
    assert_eq!(heard(&mut connection).await, None, "no close, no detach");
}

#[tokio::test]
async fn the_windows_own_close_still_ends_a_held_session() {
    let daemon = daemon();
    let terminals = Terminals::new();
    let (handle, mut connection, _window) =
        started(&daemon, &terminals, held(ChatHostRole::Terminal)).await;
    terminals.close("main", handle, Leave::Close);
    let frame = heard(&mut connection).await.unwrap();
    assert_eq!(
        frame.decode_control::<StreamCommand>().unwrap().unwrap(),
        StreamCommand::Close {}
    );
}

#[tokio::test]
async fn a_detach_leaves_a_held_session_on_purpose() {
    let daemon = daemon();
    let terminals = Terminals::new();
    let (handle, mut connection, _window) =
        started(&daemon, &terminals, held(ChatHostRole::Bridge)).await;
    terminals.close("main", handle, Leave::Detach);
    let frame = heard(&mut connection).await.unwrap();
    assert_eq!(
        frame.decode_control::<StreamCommand>().unwrap().unwrap(),
        StreamCommand::Detach {}
    );
    assert_eq!(heard(&mut connection).await, None);
}

#[tokio::test]
async fn a_taken_over_viewer_hears_why_and_leaves_the_program_alone() {
    let daemon = daemon();
    let terminals = Terminals::new();
    let (_handle, mut connection, mut window) =
        started(&daemon, &terminals, held(ChatHostRole::Bridge)).await;
    let detached = StreamEvent::Detached {
        reason: ChatHostDetachReason::TakenOver,
    };
    send(&mut connection, &detached).await;
    assert_eq!(
        shown(&mut window).await,
        Shown::Message(json!({"detached": {"reason": "taken_over"}}))
    );
    assert_eq!(heard(&mut connection).await, None);
}

#[tokio::test]
async fn a_plain_session_still_ends_with_its_page() {
    let daemon = daemon();
    let terminals = Terminals::new();
    let (_handle, mut connection, _window) =
        started(&daemon, &terminals, AttachTerminal::from(bridge())).await;
    assert_eq!(terminals.close_owned_by("main"), 1);
    let frame = heard(&mut connection).await.unwrap();
    assert_eq!(
        frame.decode_control::<StreamCommand>().unwrap().unwrap(),
        StreamCommand::Close {}
    );
}

#[test]
fn a_held_session_outlives_a_reload_but_not_its_windows_close() {
    assert_eq!(farewell(true, Some(Leave::Gone)), None);
    assert_eq!(
        farewell(true, None),
        None,
        "the window or the stream went away"
    );
    assert_eq!(farewell(true, Some(Leave::Detach)), Some(Farewell::Detach));
    assert_eq!(farewell(true, Some(Leave::Close)), Some(Farewell::Close));
}

#[test]
fn a_plain_session_ends_however_the_window_lets_go() {
    for left in [
        None,
        Some(Leave::Gone),
        Some(Leave::Detach),
        Some(Leave::Close),
    ] {
        assert_eq!(farewell(false, left), Some(Farewell::Close), "{left:?}");
    }
}
