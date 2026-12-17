//! A linked window (`cm_client::take_linked_window`): it takes its window over from this
//! computer's own daemon, and from then on reaches the window's endpoint alone. Entering one
//! can't be undone, so each case runs in a copy of this test program.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use cm_client::{Client, ConnectOptions, take_linked_window};
use cm_model::{Appearance, Language, LanguagePreference, Profile};
use cm_proto::{
    ApiError, ClientHello, ClientKind, Frame, FrameCodec, LinkedWindow, PROTOCOL_VERSION, Request,
    Response, ServerHello, StreamCommand, Welcome,
};
use futures::{SinkExt, StreamExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio_util::codec::Framed;

const HOME_VARIABLE: &str = "LINKED_WINDOW_TEST_HOME";
const CASE_VARIABLE: &str = "LINKED_WINDOW_TEST_CASE";
const COPY_TEST: &str = "live_through_a_window";
const ID: &str = "5f0c8a527c1e4b0e9a562d4c1f7b9e10";

/// What the copies run: one case each, printing what happened, a line each.
#[test]
#[ignore = "started by the other tests, in a copy of its own"]
fn live_through_a_window() {
    let Some(home) = std::env::var_os(HOME_VARIABLE) else {
        return;
    };
    let case = std::env::var(CASE_VARIABLE).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        match case.as_str() {
            "whole" => whole(Path::new(&home)).await,
            "impostor" => impostor(Path::new(&home)).await,
            other => panic!("unknown case {other}"),
        }
    });
}

async fn whole(home: &Path) {
    let own = ConnectOptions::from_env(ClientKind::Gui).unwrap();
    let endpoint = home.join("w3c91e0");
    let mut daemon = own_daemon(&own.socket, &endpoint, std::process::id());

    cm_platform::enter_linked_window();
    println!("remote={}", cm_client::is_remote_daemon());
    let before = ConnectOptions::from_env(ClientKind::Gui);
    println!("before refused={}", before.is_err());
    println!(
        "before own refused={}",
        Client::connect(&own).await.is_err()
    );

    let unknown = take_linked_window("0000").await.err().unwrap();
    println!("unknown {}", unknown.code);
    println!("heard {}", daemon.recv().await.unwrap());

    let mut held = take_linked_window(ID).await.unwrap();
    println!("heard {}", daemon.recv().await.unwrap());
    println!("title={}", held.window().title);
    let again = take_linked_window(ID).await;
    println!("again refused={}", again.is_err());

    let options = ConnectOptions::from_env(ClientKind::Gui).unwrap();
    println!(
        "endpoint={} program={} replace={:?}",
        options.socket == endpoint,
        options.daemon_program.is_some(),
        options.replace
    );
    // A daemon in development is fine: the plugin leads there.
    let other = UnixListener::bind(&endpoint).unwrap();
    let answering = tokio::spawn(async move {
        let (stream, _) = other.accept().await.unwrap();
        let connection = greeted(stream).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(connection);
    });
    println!("connected={}", Client::connect(&options).await.is_ok());
    answering.await.unwrap();
    // Nor does anything reach this computer's daemon any more.
    println!("own refused={}", Client::connect(&own).await.is_err());

    let still_open = tokio::time::timeout(Duration::from_millis(200), held.ended()).await;
    println!("open={}", still_open.is_err());
    held.close().await;
    println!("heard {}", daemon.recv().await.unwrap());
    println!("nothing else={}", daemon.try_recv().is_err());
}

/// Something else answers at the endpoint than the program the daemon named.
async fn impostor(home: &Path) {
    let own = ConnectOptions::from_env(ClientKind::Gui).unwrap();
    let endpoint = home.join("w3c91e0");
    let _daemon = own_daemon(&own.socket, &endpoint, std::process::id() + 1);
    cm_platform::enter_linked_window();
    let _held = take_linked_window(ID).await.unwrap();
    let listener = UnixListener::bind(&endpoint).unwrap();
    let options = ConnectOptions::from_env(ClientKind::Gui).unwrap();
    let refused = Client::connect(&options).await.err().unwrap();
    println!("impostor {}", refused.code);
    // Hung up on without a word.
    let (stream, _) = listener.accept().await.unwrap();
    let said = Framed::new(stream, FrameCodec::new()).next().await;
    println!("said nothing={}", said.is_none());
}

/// This computer's own daemon, which knows one window; what clients asked it, a line each.
fn own_daemon(socket: &Path, endpoint: &Path, server: u32) -> mpsc::UnboundedReceiver<String> {
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(socket).unwrap();
    let window = LinkedWindow {
        endpoint: endpoint.to_str().unwrap().to_owned(),
        server_pid: server,
        plugin: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
        name: "Weather".into(),
        icon: None,
        title: "Ada's MacBook".into(),
        banner_label: "Ada".into(),
        appearance: Appearance::System,
        language: LanguagePreference::System,
    };
    let (heard, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(hand_over(stream, window.clone(), heard.clone()));
        }
    });
    receiver
}

async fn hand_over(stream: UnixStream, window: LinkedWindow, heard: mpsc::UnboundedSender<String>) {
    let mut connection = greeted(stream).await;
    let Some(Ok(frame)) = connection.next().await else {
        return;
    };
    let request: Request = frame.decode_control().unwrap().unwrap();
    let id = request.params["id"].as_str().unwrap().to_owned();
    heard.send(format!("{} {id}", request.method)).unwrap();
    let answer = if id == ID {
        Ok(serde_json::to_value(&window).unwrap())
    } else {
        Err(ApiError::not_found("linked window", &id))
    };
    let is_taken = answer.is_ok();
    let response = Response::new(request.id, answer);
    connection
        .send(Frame::control(&response).unwrap())
        .await
        .unwrap();
    while is_taken && let Some(Ok(frame)) = connection.next().await {
        let command = frame.decode_control::<StreamCommand>().unwrap().unwrap();
        heard.send(format!("{command:?}")).unwrap();
        if command == (StreamCommand::Close {}) {
            return;
        }
    }
}

async fn greeted(stream: UnixStream) -> Framed<UnixStream, FrameCodec> {
    let mut connection = Framed::new(stream, FrameCodec::new());
    if let Some(Ok(hello)) = connection.next().await {
        assert!(matches!(
            hello.decode_control::<ClientHello>(),
            Some(Ok(ClientHello::Hello(_)))
        ));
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
    }
    connection
}

/// Runs a case in a copy of this program; what it printed.
fn in_a_copy(case: &str) -> String {
    let home = tempfile::TempDir::new().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([COPY_TEST, "--exact", "--ignored", "--nocapture", "-q"])
        .env(HOME_VARIABLE, home.path())
        .env(CASE_VARIABLE, case)
        .env("CM_HOME", home.path())
        .env("CM_PROFILE", "dev")
        .env_remove("CM_DAEMON_BIN")
        .env_remove("CM_REMOTE_DAEMON");
    let output = cm_platform::std_child_output(&mut command).unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{said}\n{output:?}");
    said
}

fn assert_said(said: &str, lines: &[&str]) {
    for line in lines {
        assert!(
            said.lines().any(|known| known.ends_with(line)),
            "missing {line:?} in:\n{said}"
        );
    }
}

#[test]
fn a_linked_window_reaches_its_own_endpoint_alone() {
    assert_said(
        &in_a_copy("whole"),
        &[
            "remote=true",
            "before refused=true",
            "before own refused=true",
            "unknown not_found",
            "heard plugin.linkedWindow 0000",
            &format!("heard plugin.linkedWindow {ID}"),
            "title=Ada's MacBook",
            "again refused=true",
            "endpoint=true program=false replace=Never",
            "connected=true",
            "own refused=true",
            "open=true",
            "heard Close",
            "nothing else=true",
        ],
    );
}

#[test]
fn a_linked_window_talks_to_the_plugins_program_alone() {
    assert_said(
        &in_a_copy("impostor"),
        &["impostor disconnected", "said nothing=true"],
    );
}
