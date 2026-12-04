//! Starting on demand, crashes, and cleanup after them. The first tests run the real
//! `cm-daemon` binary through a small launcher script that points it at a temporary folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use cm_client::{Client, ConnectOptions, Replace};
use cm_model::Profile;
use cm_platform::{Paths, ProcessIdentity};
use cm_proto::method;
use cm_proto::{ClientKind, ShutdownParams};
use common::{TestDaemon, eventually, fast_timing};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tempfile::TempDir;

struct Launcher {
    _dir: TempDir,
    paths: Paths,
    options: ConnectOptions,
}

/// Connect options that start the real daemon binary with its data in a temporary folder.
fn launcher() -> Launcher {
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    let script = dir.path().join("launch-daemon");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nCM_HOME='{}' CM_PROFILE=dev CM_RUNTIME=fake CM_SECRETS=memory exec '{}' \"$@\"\n",
            home.display(),
            env!("CARGO_BIN_EXE_cm-daemon")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let paths = Paths::with_root(Profile::Dev, home);
    let options = ConnectOptions {
        client: ClientKind::Cli,
        socket: paths.socket(),
        daemon_program: Some(script),
        start_timeout: Duration::from_secs(10),
        replace: Replace::WhenIdle,
    };
    Launcher {
        _dir: dir,
        paths,
        options,
    }
}

async fn wait_until_gone(socket: &Path) {
    let socket = socket.to_owned();
    eventually(|| {
        let socket = socket.clone();
        async move { tokio::net::UnixStream::connect(&socket).await.is_err() }
    })
    .await;
}

#[tokio::test]
async fn concurrent_clients_start_exactly_one_daemon() {
    let launcher = launcher();
    let connections =
        futures::future::join_all((0..5).map(|_| Client::connect(&launcher.options))).await;
    let pids: Vec<u32> = connections
        .iter()
        .map(|client| client.as_ref().unwrap().welcome().pid)
        .collect();
    assert!(pids.iter().all(|pid| *pid == pids[0]), "{pids:?}");

    let client = connections.into_iter().next().unwrap().unwrap();
    client
        .call::<method::SystemShutdown>(ShutdownParams { force: true })
        .await
        .unwrap();
    wait_until_gone(&launcher.paths.socket()).await;
}

#[tokio::test]
async fn a_killed_daemon_is_restarted_and_reports_the_crash() {
    let launcher = launcher();
    let client = Client::connect(&launcher.options).await.unwrap();
    let first_pid = client.welcome().pid;
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert!(!status.recovered_from_crash);

    kill(Pid::from_raw(first_pid as i32), Signal::SIGKILL).unwrap();
    eventually(|| async { ProcessIdentity::of(first_pid).unwrap().is_none() }).await;

    let client = Client::connect(&launcher.options).await.unwrap();
    assert_ne!(client.welcome().pid, first_pid);
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert!(status.recovered_from_crash);

    client
        .call::<method::SystemShutdown>(ShutdownParams { force: true })
        .await
        .unwrap();
    wait_until_gone(&launcher.paths.socket()).await;
}

fn prepared_data_dir() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    paths.create_all().unwrap();
    let data = paths.data_dir().to_owned();
    (dir, data)
}

#[tokio::test]
async fn processes_left_by_a_crashed_daemon_are_stopped() {
    let (dir, data) = prepared_data_dir();
    let mut orphan = cm_platform::spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap();
    let identity = ProcessIdentity::of(orphan.id()).unwrap().unwrap();
    let record = data.join("run/pids").join(format!("{}.json", orphan.id()));
    std::fs::write(&record, serde_json::to_vec(&identity).unwrap()).unwrap();

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let status = orphan.wait().unwrap();
    assert!(!status.success(), "the leftover process was stopped");
    assert!(!record.exists());
    daemon.stop().await;
}

#[tokio::test]
async fn the_trash_is_emptied_at_startup() {
    let (dir, data) = prepared_data_dir();
    let leftover = data.join("trash/old-account");
    std::fs::create_dir_all(leftover.join("vm")).unwrap();
    std::fs::write(leftover.join("vm/disk.img"), b"data").unwrap();

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    eventually(|| {
        let leftover = leftover.clone();
        async move { !leftover.exists() }
    })
    .await;
    daemon.stop().await;
}

#[tokio::test]
async fn logs_can_be_tailed() {
    let (dir, data) = prepared_data_dir();
    std::fs::write(
        data.join("logs/daemon.2026-01-01.log"),
        "first\nsecond\nthird\n",
    )
    .unwrap();
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let mut tail = cm_client::tail_logs(&daemon.options(), 2, false)
        .await
        .unwrap();
    let mut text = Vec::new();
    while let Some(chunk) = tail.next_chunk().await {
        text.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(text, b"second\nthird\n");
    daemon.stop().await;
}

#[tokio::test]
async fn a_start_refused_by_a_newer_database_is_not_reported_as_a_crash() {
    let (dir, _) = prepared_data_dir();
    let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
    // A clean stop, then a database a newer version left behind.
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let dir = daemon.stop().await;
    let connection = rusqlite::Connection::open(paths.state_db()).unwrap();
    connection.pragma_update(None, "user_version", 999).unwrap();
    drop(connection);

    let lock = common::take_lock(&paths).await;
    let options = cm_daemon::Options {
        paths: paths.clone(),
        runtime: cm_daemon::RuntimeChoice::Fake,
        secrets: std::sync::Arc::new(cm_platform::MemoryStore::new()),
        home: std::env::home_dir().unwrap(),
        timing: fast_timing(),
        shortcuts: common::test_shortcuts(dir.path(), "/bin/zsh"),
        endpoints: cm_daemon::Endpoints::unchecked(),
        open_app: common::AppRequests::default().opener(),
        guest_browser: cm_daemon::GuestBrowserChoice::Always,
    };
    let refused = cm_daemon::serve(
        options,
        lock,
        cm_daemon::LogFeed::new(),
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    assert!(refused.is_err(), "a newer database is refused");

    std::fs::remove_file(paths.state_db()).unwrap();
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let status = daemon
        .client()
        .await
        .call::<method::SystemStatus>(())
        .await
        .unwrap();
    assert!(
        !status.recovered_from_crash,
        "nothing ran, so nothing crashed"
    );
    daemon.stop().await;
}
