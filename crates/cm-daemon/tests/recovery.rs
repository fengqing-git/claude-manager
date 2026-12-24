//! Starting on demand, crashes, and cleanup after them. The first tests run the real
//! `cm-daemon` binary through a small launcher script that points it at a temporary folder.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use cm_client::{Client, ConnectOptions, Replace};
use cm_model::Profile;
use cm_platform::{
    Paths, ProcessIdentity, ProcessMark, ProcessTree, child_processes, std_child_output,
};
use cm_proto::method;
use cm_proto::{ClientKind, ShutdownParams};
use common::{TestDaemon, WAIT, eventually, fast_timing};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tempfile::TempDir;

/// Connect options that start the real daemon binary with its data in a temporary folder. When
/// dropped, however the test went, it ends every daemon it started.
struct Launcher {
    dir: TempDir,
    script: PathBuf,
    paths: Paths,
    options: ConnectOptions,
}

fn launcher() -> Launcher {
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    let script = dir.path().join("launch-daemon");
    // The daemon answers for itself to macOS, which keeps a program that touches the person's
    // Documents waiting until they allow it. The checkout may be in there, so the daemon gets a
    // copy of the program, a home and a folder to start in elsewhere.
    let program = dir.path().join("cm-daemon");
    let user_home = dir.path().join("user");
    std::fs::copy(env!("CARGO_BIN_EXE_cm-daemon"), &program).unwrap();
    std::fs::create_dir(&user_home).unwrap();
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    // macOS checks a new program when it first runs; for a debug build that takes about as long
    // as a daemon may take to start. Without arguments it only says how it is used.
    let usage = std_child_output(&mut Command::new(&program)).unwrap();
    assert_eq!(usage.status.code(), Some(2), "{usage:?}");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nCM_HOME='{}' CM_USER_HOME='{}' CM_PROFILE=dev CM_RUNTIME=fake CM_SECRETS=memory exec '{}' \"$@\"\n",
            home.display(),
            user_home.display(),
            program.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let paths = Paths::with_root(Profile::Dev, home);
    let options = ConnectOptions {
        client: ClientKind::Cli,
        socket: paths.socket(),
        daemon_program: Some(script.clone()),
        start_timeout: Duration::from_secs(10),
        replace: Replace::WhenIdle,
    };
    Launcher {
        dir,
        script,
        paths,
        options,
    }
}

impl Launcher {
    /// The daemons it started that still run, the script's shell before them included: the
    /// children of this process whose command line names the launcher's own folder.
    fn daemons(&self) -> io::Result<Vec<ProcessMark>> {
        let children = child_processes(std::process::id())?;
        let mut pgrep = Command::new("/usr/bin/pgrep");
        pgrep
            .args(["-P", &std::process::id().to_string(), "-f"])
            .arg(self.dir.path());
        let found = std_child_output(&mut pgrep)?;
        // 1 is for none found.
        if !matches!(found.status.code(), Some(0 | 1)) {
            return Err(io::Error::other(format!("{found:?}")));
        }
        let found = String::from_utf8_lossy(&found.stdout);
        Ok(children
            .iter()
            .filter(|child| found.lines().any(|pid| pid == child.pid.to_string()))
            .map(mark)
            // The same before and after `pgrep` looked: a number alone is reused.
            .filter(|child| child.is_running())
            .collect())
    }

    /// The programs a daemon noted as its own, which one that was killed left running.
    fn recorded(&self) -> Vec<ProcessMark> {
        let records = std::fs::read_dir(self.paths.pids_dir());
        records
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|record| std::fs::read(record.path()).ok())
            .filter_map(|record| serde_json::from_slice::<ProcessIdentity>(&record).ok())
            .map(|recorded| mark(&recorded))
            .collect()
    }

    /// Asks every daemon to end and waits; what still runs after [`WAIT`], and all it started,
    /// is killed. Fails with what even that did not end.
    fn end_all(&self) -> Result<(), String> {
        // Nothing starts another one from here on.
        let _ = std::fs::remove_file(&self.script);
        let begun = Instant::now();
        let mut asked: Vec<ProcessMark> = Vec::new();
        let mut tree = ProcessTree::default();
        loop {
            let daemons = self.daemons();
            let mut known = self.recorded();
            known.extend(daemons.iter().flatten());
            known.extend(tree.marks());
            tree = ProcessTree::noted(None, known);
            tree.follow();
            if daemons.is_ok() && tree.marks().is_empty() {
                return Ok(());
            }
            let waited = begun.elapsed();
            if waited > 2 * WAIT {
                return Err(format!(
                    "the test's daemons still run: {:?}, {daemons:?}",
                    tree.marks()
                ));
            }
            if waited > WAIT {
                tree.kill();
            } else {
                for daemon in daemons.iter().flatten() {
                    // Once: at a second signal it gives up on ending in order.
                    if !asked.contains(daemon) {
                        let _ = kill(Pid::from_raw(daemon.pid as i32), Signal::SIGTERM);
                        asked.push(*daemon);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        let Err(left) = self.end_all() else {
            return;
        };
        // The test failed already, and a second panic would end the other tests with it.
        if std::thread::panicking() {
            eprintln!("{left}");
        } else {
            panic!("{left}");
        }
    }
}

fn mark(process: &ProcessIdentity) -> ProcessMark {
    ProcessMark {
        pid: process.pid,
        start_us: process.start_time_us,
    }
}

async fn wait_until_ended(pid: u32) {
    eventually(|| async { ProcessIdentity::of(pid).unwrap().is_none() }).await;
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
    wait_until_ended(pids[0]).await;
}

#[tokio::test]
async fn a_killed_daemon_is_restarted_and_reports_the_crash() {
    let launcher = launcher();
    let client = Client::connect(&launcher.options).await.unwrap();
    let first_pid = client.welcome().pid;
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert!(!status.recovered_from_crash);

    kill(Pid::from_raw(first_pid as i32), Signal::SIGKILL).unwrap();
    wait_until_ended(first_pid).await;

    let client = Client::connect(&launcher.options).await.unwrap();
    let second_pid = client.welcome().pid;
    assert_ne!(second_pid, first_pid);
    let status = client.call::<method::SystemStatus>(()).await.unwrap();
    assert!(status.recovered_from_crash);

    client
        .call::<method::SystemShutdown>(ShutdownParams { force: true })
        .await
        .unwrap();
    wait_until_ended(second_pid).await;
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
