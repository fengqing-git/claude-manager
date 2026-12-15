//! A daemon on another computer, reached through the data folder's socket (`CM_REMOTE_DAEMON`):
//! whatever the options say, a client never starts one here, never replaces or restarts the one
//! there, and never asks it to stop. The setting is read from the environment, so each case runs
//! in a copy of this test program started with or without it.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use cm_client::{Client, ConnectOptions, Paths, Replace, restart_daemon};
use cm_model::{Language, Profile};
use cm_proto::{
    ApiError, ClientHello, ClientKind, Frame, FrameCodec, Mismatch, PROTOCOL_VERSION, Request,
    ServerHello, Welcome,
};
use futures::{SinkExt, StreamExt};
use tokio::net::UnixListener;
use tokio::task::JoinHandle;
use tokio_util::codec::Framed;

const HOME_VARIABLE: &str = "REMOTE_DAEMON_TEST_HOME";
const COPY_TEST: &str = "reach_for_the_daemon";

/// What the copies run: reach for the daemon of `$CM_HOME` every way a client does, and print
/// what happened, a line each.
#[test]
#[ignore = "started by the other tests, with and without CM_REMOTE_DAEMON"]
fn reach_for_the_daemon() {
    let Some(home) = std::env::var_os(HOME_VARIABLE) else {
        return;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(reach(Path::new(&home)));
}

async fn reach(home: &Path) {
    let options = ConnectOptions::from_env(ClientKind::Gui).unwrap();
    println!(
        "options program={} replace={:?}",
        options.daemon_program.is_some(),
        options.replace
    );
    // Options that would start a daemon, and replace or restart one, at the first chance.
    let launcher = launcher(home);
    let pushy = ConnectOptions {
        daemon_program: Some(launcher.clone()),
        replace: Replace::Always,
        start_timeout: Duration::from_secs(1),
        ..options
    };
    let socket = pushy.socket.clone();
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();

    let absent = Client::connect(&pushy).await.err().unwrap();
    println!(
        "absent {} launched={}",
        absent.code,
        launched(&launcher).await
    );
    if !cm_client::is_remote_daemon() {
        return;
    }

    // The tunnel is gone and left its socket behind.
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    let stale = Client::connect(&pushy).await.err().unwrap();
    println!(
        "stale {} launched={}",
        stale.code,
        launched(&launcher).await
    );

    // A development daemon where the other computer's should answer, such as one started here.
    let daemon = scripted(&socket, Some(welcome(Profile::Dev, false)));
    let stray = Client::connect(&pushy).await.err().unwrap();
    println!("development {}", stray.code);
    println!("development requests={:?}", daemon.await.unwrap());

    let daemon = scripted(&socket, Some(welcome(Profile::Prod, true)));
    let connected = Client::connect(&pushy).await;
    println!("outdated connected={}", connected.is_ok());
    drop(connected);
    println!("outdated requests={:?}", daemon.await.unwrap());

    let daemon = scripted(&socket, Some(mismatch()));
    let refused = Client::connect(&pushy).await.err().unwrap();
    println!("mismatch {}", refused.code);
    println!("mismatch requests={:?}", daemon.await.unwrap());

    // Accepts, but its other end never answers.
    let daemon = scripted(&socket, None);
    let silent = Client::connect(&pushy).await.err().unwrap();
    println!("silent {}", silent.code);
    println!("silent requests={:?}", daemon.await.unwrap());

    let paths = Paths::from_env().unwrap();
    let restart: ApiError = restart_daemon(&pushy, &paths).await.err().unwrap();
    println!(
        "restart {} launched={}",
        restart.code,
        launched(&launcher).await
    );
}

/// A daemon program that only leaves a mark beside itself.
fn launcher(home: &Path) -> PathBuf {
    let program = home.join("cm-daemon-stand-in");
    std::fs::write(&program, "#!/bin/sh\n: > \"$0.launched\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Whether `launcher` ran, given a moment to.
async fn launched(launcher: &Path) -> bool {
    tokio::time::sleep(Duration::from_millis(300)).await;
    launcher.with_extension("launched").exists()
}

/// A daemon running accounts, `outdated` when an update left it running the old program.
fn welcome(profile: Profile, outdated: bool) -> ServerHello {
    ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: cm_proto::VERSION.into(),
        pid: 4242,
        profile,
        language: Language::ZhCn,
        outdated,
        busy: true,
        login: None,
    })
}

fn mismatch() -> ServerHello {
    ServerHello::Mismatch(Mismatch {
        protocol: PROTOCOL_VERSION + 1,
        daemon_version: "9.0.0".into(),
        busy: false,
    })
}

/// One connection on a fresh `socket`, greeted with `greeting` (none: never answered); the methods
/// the client asked for until it hung up or, once greeted, kept quiet for a second. A client
/// keeps its connection open after it is dropped, until the daemon hangs up.
fn scripted(socket: &Path, greeting: Option<ServerHello>) -> JoinHandle<Vec<String>> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut connection = Framed::new(stream, FrameCodec::new());
        let hello = connection.next().await.unwrap().unwrap();
        assert!(matches!(
            hello.decode_control::<ClientHello>(),
            Some(Ok(ClientHello::Hello(_)))
        ));
        let is_greeted = greeting.is_some();
        if let Some(greeting) = greeting {
            connection
                .send(Frame::control(&greeting).unwrap())
                .await
                .unwrap();
        }
        let mut methods = Vec::new();
        loop {
            let next = if is_greeted {
                match tokio::time::timeout(Duration::from_secs(1), connection.next()).await {
                    Ok(next) => next,
                    Err(_quiet) => break,
                }
            } else {
                connection.next().await
            };
            let Some(Ok(frame)) = next else {
                break;
            };
            if let Some(Ok(request)) = frame.decode_control::<Request>() {
                methods.push(request.method);
            }
        }
        methods
    })
}

/// Runs [`reach_for_the_daemon`] in a copy of this program with `remote` as `CM_REMOTE_DAEMON`;
/// what it printed.
fn reach_in_a_copy(remote: Option<&str>) -> String {
    let home = tempfile::TempDir::new().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([COPY_TEST, "--exact", "--ignored", "--nocapture", "-q"])
        .env(HOME_VARIABLE, home.path())
        .env("CM_HOME", home.path())
        .env("CM_PROFILE", "dev")
        .env_remove("CM_DAEMON_BIN")
        .env_remove("CM_REMOTE_DAEMON");
    if let Some(remote) = remote {
        command.env("CM_REMOTE_DAEMON", remote);
    }
    let output = cm_platform::std_child_output(&mut command).unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{said}\n{output:?}");
    said
}

#[test]
fn a_remote_daemon_is_only_ever_connected_to() {
    let said = reach_in_a_copy(Some("1"));
    for line in [
        "options program=false replace=Never",
        // Nothing starts in its place while the tunnel is down, socket file or not.
        "absent disconnected launched=false",
        "stale disconnected launched=false",
        // Nor is a development one used in its place.
        "development disconnected",
        "development requests=[]",
        // An outdated one is used as it is, even by options that would replace it.
        "outdated connected=true",
        "outdated requests=[]",
        "mismatch incompatible_version",
        "mismatch requests=[]",
        "silent disconnected",
        "silent requests=[]",
        "restart invalid_request launched=false",
    ] {
        assert!(said.contains(line), "missing {line:?} in:\n{said}");
    }
}

#[test]
fn without_a_remote_daemon_clients_start_one_as_before() {
    for remote in [None, Some(""), Some("0")] {
        let said = reach_in_a_copy(remote);
        for line in [
            "options program=true replace=WhenIdle",
            "absent disconnected launched=true",
        ] {
            assert!(
                said.contains(line),
                "{remote:?}: missing {line:?} in:\n{said}"
            );
        }
        assert!(!said.contains("stale"), "{remote:?}:\n{said}");
    }
}
