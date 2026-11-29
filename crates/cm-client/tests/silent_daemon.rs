//! A daemon that accepts connections but never answers, played by a copy of this test program
//! named `cm-daemon` (so it passes as one, outside an app bundle, which test programs accept).
//! Every stand-in is killed and reaped by its guard, and exits by itself once this program is
//! gone.
#![allow(clippy::unwrap_used)]
#![cfg(target_os = "macos")]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use cm_client::{Client, ConnectOptions, Paths, Replace, find_daemon, restart_daemon};
use cm_model::{Language, Profile};
use cm_proto::{
    ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, PROTOCOL_VERSION, ServerHello, Welcome,
};
use futures::{SinkExt, StreamExt};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

const SOCKET_VARIABLE: &str = "STAND_IN_SOCKET";
const STAND_IN_TEST: &str = "stand_in_silent_daemon";
const STAND_IN_LIFETIME: Duration = Duration::from_secs(60);
const SIGTERM: i32 = 15;

/// What the copies run: listen, never accept, and wait.
#[test]
#[ignore = "started by the other tests as a silent background service"]
fn stand_in_silent_daemon() {
    let Some(socket) = std::env::var_os(SOCKET_VARIABLE) else {
        return;
    };
    let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let parent = std::os::unix::process::parent_id();
    let started = Instant::now();
    while std::os::unix::process::parent_id() == parent && started.elapsed() < STAND_IN_LIFETIME {
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct StandIn(Child);

impl StandIn {
    /// Starts a copy of this program at `program`, silent on `socket`.
    fn start(program: &Path, socket: &Path) -> Self {
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), program).unwrap();
        let mut command = Command::new(program);
        command
            .args([
                STAND_IN_TEST,
                "--exact",
                "--ignored",
                "--test-threads=1",
                "-q",
            ])
            .env(SOCKET_VARIABLE, socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let stand_in = Self(cm_platform::spawn_std_child(&mut command).unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !socket.exists() {
            assert!(Instant::now() < deadline, "the stand-in listens");
            std::thread::sleep(Duration::from_millis(20));
        }
        stand_in
    }

    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }

    /// Waits for it to end, which something else caused.
    fn ended(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the stand-in was stopped");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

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

/// Plays the daemon that starts after the silent one (`old`) is gone, then answers one
/// handshake.
fn new_daemon(socket: &Path, old: u32) -> tokio::task::JoinHandle<Connection> {
    let socket = socket.to_owned();
    tokio::spawn(async move {
        // Exited, or a zombie this test has yet to reap.
        while cm_platform::ProcessIdentity::of(old).unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // The stand-in leaves its socket file behind.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let mut connection = Framed::new(stream, FrameCodec::new());
        let hello = connection.next().await.unwrap().unwrap();
        assert!(matches!(
            hello.decode_control::<ClientHello>(),
            Some(Ok(ClientHello::Hello(_)))
        ));
        connection
            .send(Frame::control(&welcome()).unwrap())
            .await
            .unwrap();
        connection
    })
}

/// A launcher that does nothing; the test plays the new daemon itself.
fn idle_launcher(dir: &Path) -> PathBuf {
    let script = dir.join("launch");
    std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn options(socket: &Path, program: PathBuf, replace: Replace) -> ConnectOptions {
    ConnectOptions {
        daemon_program: Some(program),
        replace,
        ..ConnectOptions::existing(ClientKind::Cli, socket.to_owned())
    }
}

fn expect_silent(outcome: Result<Client, cm_proto::ApiError>) {
    match outcome {
        Ok(_) => panic!("the silent daemon answered"),
        Err(error) => assert_eq!(error.code, ErrorCode::Disconnected),
    }
}

#[tokio::test]
async fn a_silent_daemon_of_another_copy_of_the_app_is_replaced() {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let mut old = StandIn::start(&dir.path().join("old/cm-daemon"), &socket);
    let server = new_daemon(&socket, old.0.id());
    let options = options(&socket, idle_launcher(dir.path()), Replace::WhenIdle);
    let client = Client::connect(&options).await.unwrap();
    assert_eq!(client.welcome().pid, 4242);
    assert_eq!(old.ended().signal(), Some(SIGTERM));
    drop(server.await.unwrap());
}

#[tokio::test]
async fn a_silent_daemon_running_this_very_program_is_left_alone() {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let program = dir.path().join("app/cm-daemon");
    let mut daemon = StandIn::start(&program, &socket);
    expect_silent(Client::connect(&options(&socket, program, Replace::Always)).await);
    assert!(daemon.is_running());
}

#[tokio::test]
async fn a_client_that_never_replaces_leaves_a_silent_daemon_alone() {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let mut old = StandIn::start(&dir.path().join("old/cm-daemon"), &socket);
    let launcher = idle_launcher(dir.path());
    expect_silent(Client::connect(&options(&socket, launcher, Replace::Never)).await);
    assert!(old.is_running());
}

#[tokio::test]
async fn restarting_stops_even_this_programs_own_silent_daemon() {
    let dir = TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    std::fs::create_dir_all(paths.run_dir()).unwrap();
    let program = dir.path().join("app/cm-daemon");
    let mut daemon = StandIn::start(&program, &paths.socket());

    let found = find_daemon(&paths).await.unwrap().unwrap();
    assert_eq!(found.pid(), daemon.0.id());
    assert!(found.is_verified(), "{:?}", found.refusal());
    assert_eq!(found.runs_program(&program), Some(true));

    let server = new_daemon(&paths.socket(), daemon.0.id());
    let launching = options(&paths.socket(), idle_launcher(dir.path()), Replace::Always);
    let welcome = restart_daemon(&launching, &paths).await.unwrap();
    assert_eq!(welcome.pid, 4242);
    assert_eq!(daemon.ended().signal(), Some(SIGTERM));
    drop(server.await.unwrap());
}

#[tokio::test]
async fn nothing_holds_an_unused_data_folder() {
    let dir = TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    assert!(find_daemon(&paths).await.unwrap().is_none());
}
