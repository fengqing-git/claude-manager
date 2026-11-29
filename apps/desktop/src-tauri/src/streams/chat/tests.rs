//! A window's chat viewers: against a scripted daemon for what goes over the connection, and
//! against a scripted watch for how a window that falls behind holds reading back.

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Language, Profile};
use cm_platform::ipc::{Listener, Stream as IpcStream};
use cm_proto::chat::{ChatEvent, ChatEventBody, desktop::AppRequestKind};
use cm_proto::{
    ChatWatchEvent, ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, PROTOCOL_VERSION,
    Request, Response, ServerHello, StreamCommand, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio_util::codec::Framed;

use super::*;

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
const SESSION: &str = "33333333-2222-4333-8444-555555555555";
const NEXT_SESSION: &str = "44444444-2222-4333-8444-555555555555";

type Connection = Framed<IpcStream, FrameCodec>;

/// A window's Channel, and the messages that reach it.
fn window() -> (Channel<InvokeResponseBody>, mpsc::UnboundedReceiver<Value>) {
    let (shown, window) = mpsc::unbounded_channel();
    let channel = Channel::new(move |body| {
        let InvokeResponseBody::Json(json) = body else {
            panic!("a chat watch sends only JSON");
        };
        let _ = shown.send(serde_json::from_str(&json).expect("the shell sends JSON"));
        Ok(())
    });
    (channel, window)
}

async fn shown(window: &mut mpsc::UnboundedReceiver<Value>) -> Value {
    tokio::time::timeout(Duration::from_secs(10), window.recv())
        .await
        .expect("the window gets a message")
        .expect("the stream is still open")
}

/// Whether the window gets nothing more for a while; with paused time, once all is idle.
async fn is_quiet(window: &mut mpsc::UnboundedReceiver<Value>) -> bool {
    tokio::time::timeout(Duration::from_secs(1), window.recv())
        .await
        .is_err()
}

fn chat(session: &str) -> ChatRef {
    ChatRef {
        instance: INSTANCE.parse().expect("an id"),
        session: session.to_owned(),
    }
}

fn request(place: &str) -> ChatWatchRequest {
    ChatWatchRequest::decode(json!({
        "chat": {"instance": INSTANCE, "session": SESSION},
        "epoch": "e1",
        "after": 2,
        "place": place,
    }))
    .unwrap()
}

fn events(seqs: &[u64], next: u64, text: &str) -> ChatEventBatch {
    ChatEventBatch {
        chat: chat(SESSION),
        epoch: "e1".into(),
        events: seqs
            .iter()
            .map(|seq| ChatEvent {
                seq: *seq,
                at: "2026-11-21T08:00:00Z".parse().expect("a time"),
                body: ChatEventBody::TextAppended {
                    id: "a-1".into(),
                    text: text.to_owned(),
                },
            })
            .collect(),
        next,
    }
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

/// Accepts the watch's connection, greets it and reads its request.
async fn accept(listener: &Listener) -> (Connection, Request) {
    let stream = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .expect("the shell connects")
        .unwrap();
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
    send_frame(&mut connection, &welcome).await;
    let frame = connection.next().await.unwrap().unwrap();
    let request = frame.decode_control::<Request>().unwrap().unwrap();
    (connection, request)
}

async fn send_frame(connection: &mut Connection, message: &impl Serialize) {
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

/// Opens a watch of the main window's tab; the daemon accepts it.
async fn watching(
    daemon: &Daemon,
    watches: &ChatWatches,
) -> (u32, Connection, mpsc::UnboundedReceiver<Value>) {
    let (channel, mut window) = window();
    let handle = watches
        .open("main", daemon.options.clone(), request("tab"), channel)
        .unwrap();
    let (mut connection, request) = accept(&daemon.listener).await;
    assert_eq!(request.method, "chat.watch");
    let accepted = Response::new(request.id, Ok(json!({"viewer": "main:tab"})));
    send_frame(&mut connection, &accepted).await;
    assert_eq!(
        shown(&mut window).await,
        json!({"watching": {"viewer": "main:tab"}})
    );
    (handle, connection, window)
}

fn opened(next: u64) -> ChatWatchEvent {
    ChatWatchEvent::Opened(ChatOpened::Events {
        events: Vec::new(),
        next,
        has_later: false,
    })
}

#[test]
fn the_page_names_the_place_and_the_shell_names_the_window() {
    let params = request("preview").for_window("main").unwrap();
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        json!({
            "chat": {"instance": INSTANCE, "session": SESSION},
            "epoch": "e1",
            "after": 2,
            "viewer": {"window": "main", "place": "preview"},
        })
    );
    let as_another = ChatWatchRequest::decode(json!({
        "chat": {"instance": INSTANCE, "session": SESSION},
        "place": "tab",
        "viewer": {"window": "settings", "place": "tab"},
    }))
    .unwrap_err();
    assert_eq!(as_another.code, ErrorCode::InvalidRequest);
    assert_eq!(as_another.param("method"), Some("chat.watch"));
    let elsewhere = ChatWatchRequest::decode(json!({
        "chat": {"instance": INSTANCE, "session": SESSION},
        "place": "sidebar",
    }));
    assert!(elsewhere.is_err());
    let unnamed = ChatWatchRequest::decode(json!({
        "chat": {"instance": INSTANCE, "session": "../x"},
        "place": "tab",
    }))
    .unwrap()
    .for_window("main")
    .unwrap_err();
    assert_eq!(unnamed.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn hands_on_what_the_daemon_sends_in_its_order() {
    let daemon = daemon();
    let watches = ChatWatches::new();
    let (channel, mut window) = window();
    watches
        .open("main", daemon.options.clone(), request("tab"), channel)
        .unwrap();
    let (mut connection, request) = accept(&daemon.listener).await;
    assert_eq!(request.method, "chat.watch");
    assert_eq!(
        request.params,
        json!({
            "chat": {"instance": INSTANCE, "session": SESSION},
            "epoch": "e1",
            "after": 2,
            "viewer": {"window": "main", "place": "tab"},
        })
    );
    let accepted = Response::new(request.id, Ok(json!({"viewer": "main:tab"})));
    send_frame(&mut connection, &accepted).await;
    send_frame(&mut connection, &opened(3)).await;
    send_frame(
        &mut connection,
        &ChatWatchEvent::Events(events(&[3], 4, "hi")),
    )
    .await;
    let asked = ChatAppRequest {
        id: "p-1".into(),
        kind: AppRequestKind::Sessions,
        input: None,
        is_withdrawn: false,
    };
    send_frame(&mut connection, &ChatWatchEvent::AppRequest(asked)).await;
    let followed = ChatWatchEvent::Followed {
        chat: chat(NEXT_SESSION),
    };
    send_frame(&mut connection, &followed).await;

    assert_eq!(
        shown(&mut window).await,
        json!({"watching": {"viewer": "main:tab"}})
    );
    assert_eq!(
        shown(&mut window).await,
        json!({"opened": {"kind": "events", "events": [], "next": 3, "hasLater": false}})
    );
    let batch = shown(&mut window).await;
    assert_eq!(batch["events"]["events"][0]["seq"], 3);
    assert_eq!(
        batch["events"]["events"][0]["body"],
        json!({"kind": "textAppended", "id": "a-1", "text": "hi"})
    );
    assert_eq!(
        shown(&mut window).await,
        json!({"appRequest": {"id": "p-1", "kind": "sessions", "isWithdrawn": false}})
    );
    assert_eq!(
        shown(&mut window).await,
        json!({"followed": {
            "previous": {"instance": INSTANCE, "session": SESSION},
            "chat": {"instance": INSTANCE, "session": NEXT_SESSION},
        }})
    );
}

#[tokio::test]
async fn a_window_that_goes_away_or_closes_lets_the_viewer_go() {
    let daemon = daemon();
    let watches = ChatWatches::new();

    let (_handle, mut reloaded, _window) = watching(&daemon, &watches).await;
    assert_eq!(watches.close_owned_by("settings"), 0, "another window's");
    assert_eq!(watches.close_owned_by("main"), 1);
    let farewell = heard(&mut reloaded).await.expect("a farewell");
    assert_eq!(
        farewell.decode_control::<StreamCommand>().unwrap().unwrap(),
        StreamCommand::Close {}
    );
    assert_eq!(heard(&mut reloaded).await, None, "then the connection ends");

    let (handle, mut closed, _window) = watching(&daemon, &watches).await;
    watches.close("settings", handle);
    watches.close("main", handle);
    let farewell = heard(&mut closed).await.expect("a farewell");
    assert_eq!(
        farewell.decode_control::<StreamCommand>().unwrap().unwrap(),
        StreamCommand::Close {}
    );
    assert_eq!(heard(&mut closed).await, None);
    assert_eq!(
        watches.ack("main", handle, 1).await.unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn catches_up_by_itself_after_falling_behind() {
    let daemon = daemon();
    let watches = ChatWatches::new();
    let (_handle, mut first, mut window) = watching(&daemon, &watches).await;
    send_frame(&mut first, &opened(3)).await;
    send_frame(&mut first, &ChatWatchEvent::Events(events(&[3], 4, "a"))).await;
    send_frame(&mut first, &ChatWatchEvent::Lagged { next: 9 }).await;
    assert!(shown(&mut window).await.get("opened").is_some());
    assert!(shown(&mut window).await.get("events").is_some());

    let (mut again, request) = accept(&daemon.listener).await;
    assert_eq!(request.method, "chat.watch");
    assert_eq!(request.params["epoch"], "e1");
    assert_eq!(
        request.params["after"], 3,
        "right after the last event it has"
    );
    assert_eq!(
        request.params["viewer"],
        json!({"window": "main", "place": "tab"})
    );
    let accepted = Response::new(request.id, Ok(json!({"viewer": "main:tab"})));
    send_frame(&mut again, &accepted).await;
    send_frame(&mut again, &opened(9)).await;
    assert_eq!(
        shown(&mut window).await,
        json!({"opened": {"kind": "events", "events": [], "next": 9, "hasLater": false}}),
        "the window sees no lag, only the events it missed"
    );
}

#[tokio::test]
async fn refusals_and_failures_reach_the_window_in_the_contracts_shape() {
    let daemon = daemon();
    let watches = ChatWatches::new();
    let (channel, mut window) = window();
    watches
        .open("main", daemon.options.clone(), request("tab"), channel)
        .unwrap();
    let (mut refused, request) = accept(&daemon.listener).await;
    let unsupported = ApiError::invalid_request("the chat service is not supported yet")
        .with_param("reason", "unsupported");
    send_frame(&mut refused, &Response::new(request.id, Err(unsupported))).await;
    assert_eq!(
        shown(&mut window).await,
        json!({"error": {
            "code": "invalid_request",
            "message": "the chat service is not supported yet",
            "params": {"reason": "unsupported"},
        }})
    );
    assert_eq!(window.recv().await, None, "nothing follows");

    let (handle, mut failing, mut window) = watching(&daemon, &watches).await;
    let gone = ApiError::not_found("conversation", SESSION);
    send_frame(&mut failing, &ChatWatchEvent::Error(gone.clone())).await;
    assert_eq!(
        shown(&mut window).await,
        json!({"error": serde_json::to_value(&gone).unwrap()})
    );
    assert_eq!(window.recv().await, None);
    for _ in 0..100 {
        if watches.ack("main", handle, 1).await.is_err() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("an ended watch frees its handle");
}

/// A watch whose items the test hands out.
struct Scripted {
    items: mpsc::UnboundedReceiver<ChatWatchItem>,
}

impl WatchSource for Scripted {
    fn viewer(&self) -> &str {
        "main:tab"
    }

    fn next_item(&mut self) -> impl Future<Output = Option<ChatWatchItem>> + Send {
        self.items.recv()
    }
}

/// Starts a pump over scripted items: what to send it, how to acknowledge, what it shows.
fn pumping() -> (
    mpsc::UnboundedSender<ChatWatchItem>,
    mpsc::Sender<Input>,
    mpsc::UnboundedReceiver<Value>,
) {
    let (items, scripted) = mpsc::unbounded_channel();
    let (acks, inputs) = mpsc::channel(16);
    let (channel, window) = window();
    tokio::spawn(async move {
        pump(Scripted { items: scripted }, &channel, inputs).await;
    });
    (items, acks, window)
}

#[tokio::test(start_paused = true)]
async fn a_window_that_falls_behind_holds_reading_back() {
    let (items, acks, mut window) = pumping();
    for seq in 1..=200 {
        items
            .send(ChatWatchItem::Events(events(&[seq], seq + 1, "x")))
            .unwrap();
    }
    let mut received = 0;
    while !is_quiet(&mut window).await {
        received += 1;
    }
    assert_eq!(
        received, MAX_ON_THE_WAY_MESSAGES,
        "watching and the first events"
    );
    acks.send(Input::Ack(10)).await.unwrap();
    let mut more = Vec::new();
    while !is_quiet(&mut window).await {
        more.push(());
    }
    assert_eq!(more.len(), 10, "as many as the window handled");
    // A confused window can't make room it wasn't given.
    acks.send(Input::Ack(u32::MAX)).await.unwrap();
    let mut rest = 0;
    while !is_quiet(&mut window).await {
        rest += 1;
    }
    assert_eq!(rest, MAX_ON_THE_WAY_MESSAGES);
}

#[tokio::test(start_paused = true)]
async fn large_messages_hold_reading_back_by_size() {
    let (items, acks, mut window) = pumping();
    let text = "x".repeat(512 * 1024);
    for seq in 1..=12 {
        items
            .send(ChatWatchItem::Events(events(&[seq], seq + 1, &text)))
            .unwrap();
    }
    let mut seqs = Vec::new();
    while let Ok(Some(message)) = tokio::time::timeout(Duration::from_secs(1), window.recv()).await
    {
        if let Some(seq) = message["events"]["events"][0]["seq"].as_u64() {
            seqs.push(seq);
        }
    }
    // Room for 2 MiB, and the message that goes beyond it.
    assert_eq!(seqs, [1, 2, 3, 4]);
    acks.send(Input::Ack(5)).await.unwrap();
    let mut next = Vec::new();
    while let Ok(Some(message)) = tokio::time::timeout(Duration::from_secs(1), window.recv()).await
    {
        next.push(message["events"]["events"][0]["seq"].as_u64().unwrap());
    }
    assert_eq!(next, [5, 6, 7, 8]);
}

#[tokio::test(start_paused = true)]
async fn the_last_message_is_why_the_watch_ended() {
    let (items, _acks, mut window) = pumping();
    items
        .send(ChatWatchItem::Failed(ApiError::new(
            ErrorCode::Busy,
            "the conversation kept outrunning this viewer",
        )))
        .unwrap();
    assert!(shown(&mut window).await.get("watching").is_some());
    assert_eq!(shown(&mut window).await["error"]["code"], "busy");
    assert_eq!(window.recv().await, None);

    let (items, _acks, mut window) = pumping();
    drop(items);
    assert!(shown(&mut window).await.get("watching").is_some());
    assert_eq!(shown(&mut window).await["error"]["code"], "disconnected");
    assert_eq!(window.recv().await, None);
}
