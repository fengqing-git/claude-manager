//! The next session of an app against a scripted daemon that has yet to let go of the last one.

use std::cell::Cell;

use cm_client::ConnectOptions;
use cm_model::{InstanceId, Language, Profile};
use cm_platform::ipc::Listener;
use cm_proto::method::{DesktopOpen, Method as _};
use cm_proto::{
    ClientHello, ClientKind, Frame, FrameCodec, PROTOCOL_VERSION, Request, Response, ServerHello,
    Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::time::Instant;
use tokio_util::codec::Framed;

use super::*;

fn welcome() -> Welcome {
    Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: cm_proto::VERSION.to_owned(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    }
}

fn refusal() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "Google Chrome is already open for this account",
    )
    .with_param("account", "w1")
}

/// Refuses to open the app the first `refusals` times it is asked.
async fn serve(listener: &Listener, refusals: usize, asked: &Cell<usize>) {
    loop {
        let stream = listener.accept().await.unwrap();
        let mut connection = Framed::new(stream, FrameCodec::new());
        let hello = connection.next().await.unwrap().unwrap();
        let ClientHello::Hello(_) = hello.decode_control::<ClientHello>().unwrap().unwrap();
        let greeting = Frame::control(&ServerHello::Welcome(welcome())).unwrap();
        connection.send(greeting).await.unwrap();
        let request = connection.next().await.unwrap().unwrap();
        let request = request.decode_control::<Request>().unwrap().unwrap();
        assert_eq!(request.method, DesktopOpen::NAME);
        let is_refused = asked.get() < refusals;
        asked.set(asked.get() + 1);
        let body = if is_refused {
            Err(refusal())
        } else {
            Ok(json!({}))
        };
        let answer = Frame::control(&Response::new(request.id, body)).unwrap();
        connection.send(answer).await.unwrap();
    }
}

/// Opens Google Chrome: how it went, how often the daemon was asked, and how long it took.
async fn open(is_next: bool, refusals: usize) -> (Result<(), ApiError>, usize, Duration) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let link = DaemonLink::new(options, None, false);
    let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
    let (asked, started) = (Cell::new(0), Instant::now());
    let opened = tokio::select! {
        opened = open_stream(&link, key, is_next) => opened.map(|_| ()),
        () = serve(&listener, refusals, &asked) => unreachable!("it serves for ever"),
    };
    (opened, asked.get(), started.elapsed())
}

#[tokio::test(start_paused = true)]
async fn the_next_session_waits_for_the_daemon_to_let_go_of_the_last() {
    let (opened, asked, waited) = open(true, 5).await;
    assert_eq!(opened, Ok(()));
    assert_eq!((asked, waited), (6, RELEASE_RETRY * 5));
}

#[tokio::test(start_paused = true)]
async fn an_app_another_app_shows_by_then_is_not_waited_for_for_ever() {
    let (opened, _, waited) = open(true, usize::MAX).await;
    assert!(elsewhere::is_refusal(&opened.unwrap_err()));
    assert_eq!(waited, RELEASE_WAIT);

    // Opened with no session here just before, it can only be another app's.
    let (opened, asked, waited) = open(false, usize::MAX).await;
    assert!(elsewhere::is_refusal(&opened.unwrap_err()));
    assert_eq!((asked, waited), (1, Duration::ZERO));
}
