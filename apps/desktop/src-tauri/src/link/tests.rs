//! The supervisor against a scripted daemon: once the app stops the daemon the link stays
//! down, and `resume` connects again.

use std::time::Duration;

use cm_model::{Language, Profile};
use cm_platform::ipc::Listener;
use cm_proto::{
    ClientHello, ClientKind, Frame, FrameCodec, PROTOCOL_VERSION, Request, Response, ServerHello,
};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_util::codec::Framed;

use super::*;

/// Accepts one connection, greets it and answers every request with `null` until
/// `system.shutdown`, after which it hangs up like a stopping daemon.
async fn serve_once(listener: &Listener) {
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
    connection
        .send(Frame::control(&welcome).unwrap())
        .await
        .unwrap();
    while let Some(Ok(frame)) = connection.next().await {
        let Some(Ok(request)) = frame.decode_control::<Request>() else {
            continue;
        };
        let answer = Response::new(request.id, Ok(Value::Null));
        connection
            .send(Frame::control(&answer).unwrap())
            .await
            .unwrap();
        if request.method == "system.shutdown" {
            return;
        }
    }
}

async fn wait_for(link: &DaemonLink, wanted: &ConnectionState) {
    let mut state = link.watch_state();
    tokio::time::timeout(
        Duration::from_secs(10),
        state.wait_for(|state| state == wanted),
    )
    .await
    .expect("the link reaches the state")
    .unwrap();
}

#[tokio::test]
async fn stays_down_after_stopping_the_daemon_until_resumed() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = Listener::bind(&socket).unwrap();
    let link = DaemonLink::new(ConnectOptions::existing(ClientKind::Gui, socket), None);
    link.start();
    let first = async {
        serve_once(&listener).await;
    };
    let stop = async {
        wait_for(&link, &ConnectionState::Connected).await;
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(first, stop);

    let reconnected = tokio::time::timeout(Duration::from_millis(1500), listener.accept()).await;
    assert!(
        reconnected.is_err(),
        "the link must not reconnect after stopping the daemon"
    );

    link.resume();
    link.resume();
    let second = async {
        serve_once(&listener).await;
    };
    let connected = async {
        wait_for(&link, &ConnectionState::Connected).await;
        assert!(link.shared.supervising.load(Ordering::SeqCst));
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(second, connected);
    let third = tokio::time::timeout(Duration::from_millis(1500), listener.accept()).await;
    assert!(
        third.is_err(),
        "one supervisor only, and it stays down again"
    );
}

#[tokio::test]
async fn says_when_a_daemon_that_does_not_answer_waits_on_the_keychain() {
    let dir = tempfile::tempdir().unwrap();
    let paths = cm_client::Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    // A daemon that holds the folder and has been inside a keychain call for a while.
    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    let _lock = cm_platform::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    let note = paths.keychain_wait_file();
    std::fs::write(&note, "4242\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(5))
        .unwrap();

    let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
    let link = DaemonLink::new(options, Some(paths.clone()));
    link.start();
    wait_for(&link, &ConnectionState::WaitingForKeychain).await;

    // The person answered: the call ended, and the daemon starts answering.
    std::fs::remove_file(&note).unwrap();
    let listener = Listener::bind(&paths.socket()).unwrap();
    let serve = async {
        serve_once(&listener).await;
    };
    let connected = async {
        wait_for(&link, &ConnectionState::Connected).await;
        link.stop_daemon().await.unwrap();
    };
    tokio::join!(serve, connected);
}

#[tokio::test]
async fn a_short_keychain_call_is_no_wait() {
    let dir = tempfile::tempdir().unwrap();
    let paths = cm_client::Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    std::fs::write(paths.pid_file(), "4242\n").unwrap();
    let _lock = cm_platform::SingleInstanceLock::try_acquire(&paths.lock_file())
        .unwrap()
        .unwrap();
    std::fs::write(paths.keychain_wait_file(), "4242\n").unwrap();

    let options = ConnectOptions::existing(ClientKind::Gui, paths.socket());
    let link = DaemonLink::new(options, Some(paths));
    link.start();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(link.state(), ConnectionState::Connecting);
    link.shared.stays_down.store(true, Ordering::SeqCst);
}
