//! The daemon's background sync of shared-project conversations, in real time, against a Mac
//! conversation that keeps growing while its two copies conflict: the account's archive must
//! keep one copy per side instead of a new copy on every sync.
//!
//! Runs for about a minute, so it is ignored by default. Needs `--features fake` (no sign-in);
//! no VM starts and the user's own home folder is never used:
//! `TMPDIR=/tmp/cmt/ cargo test -p cm-daemon --features fake --test host_session_conflicts -- --ignored --nocapture`
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs::{self, FileTimes, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use cm_proto::{AddFolder, InstancePatch, UpdateInstance, method};
use common::real::RealDaemon;
use common::{canonical, project_dir};
use serde_json::json;
use uuid::Uuid;

const WRITING: Duration = Duration::from_secs(60);

fn record(cwd: &Path, id: Uuid, text: &str) -> Vec<u8> {
    let line = json!({
        "type": "user",
        "uuid": Uuid::new_v4().to_string(),
        "sessionId": id.to_string(),
        "cwd": cwd,
        "message": {"role": "user", "content": text},
    });
    format!("{line}\n").into_bytes()
}

fn append(path: &Path, bytes: &[u8]) {
    OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = match fs::read_dir(directory) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    names
}

async fn wait_for(what: &str, limit: Duration, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + limit;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen in time");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "runs in real time for about a minute"]
async fn a_growing_conflicted_conversation_keeps_one_copy_per_side() {
    let (daemon, accounts) = RealDaemon::start_with_accounts(&["Work"]).await;
    let client = daemon.client().await;
    let account = accounts[0].id;
    let project = project_dir();
    let project_path = canonical(project.path());
    client
        .call::<method::FolderAdd>(AddFolder {
            path: project_path.to_str().unwrap().into(),
            instances: vec!["Work".into()],
            replace: false,
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: account,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();

    let id = Uuid::new_v4();
    let key: String = project_path
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let host_dir = daemon.home.path().join(".claude/projects").join(&key);
    fs::create_dir_all(&host_dir).unwrap();
    let host = host_dir.join(format!("{id}.jsonl"));
    let mut history = Vec::new();
    for turn in 0..2_000 {
        history.extend(record(
            &project_path,
            id,
            &format!("turn {turn} {}", "x".repeat(900)),
        ));
    }
    fs::write(&host, &history).unwrap();

    let sessions = daemon
        .daemon
        .paths
        .instances_dir()
        .join(account.to_string())
        .join("host-project-sessions");
    let remote: PathBuf = sessions
        .join("current")
        .join(&key)
        .join(format!("{id}.jsonl"));
    let archive = sessions.join("archive");
    wait_for("the first import", Duration::from_secs(60), || {
        fs::metadata(&remote).is_ok_and(|found| found.len() == history.len() as u64)
    })
    .await;
    println!("imported {} bytes into the account", history.len());

    for (path, title) in [(&host, "Mac"), (&remote, "VM")] {
        let line =
            json!({"type": "custom-title", "sessionId": id.to_string(), "customTitle": title});
        append(path, format!("{line}\n").as_bytes());
    }
    let expected = vec![
        format!("conflict-host-{id}.jsonl"),
        format!("conflict-vm-{id}.jsonl"),
    ];
    wait_for("the conflict copies", Duration::from_secs(60), || {
        names(&archive) == expected
    })
    .await;
    let host_at_conflict = fs::read(&host).unwrap();
    let remote_at_conflict = fs::read(&remote).unwrap();

    let started = Instant::now();
    let mut writes = 0;
    let mut most = 0;
    while started.elapsed() < WRITING {
        append(
            &host,
            &record(&project_path, id, &format!("still writing {writes}")),
        );
        writes += 1;
        let found = names(&archive);
        most = most.max(found.len());
        assert!(
            found.iter().all(|name| expected.contains(name)),
            "unexpected archive entries after {writes} writes: {found:?}"
        );
        if writes % 20 == 0 {
            println!(
                "{:>3}s: {writes} writes, Mac copy {} bytes, archive {found:?}",
                started.elapsed().as_secs(),
                fs::metadata(&host).unwrap().len()
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(names(&archive), expected);
    assert_eq!(most, 2);
    assert_eq!(
        fs::read(archive.join(&expected[0])).unwrap(),
        host_at_conflict
    );
    assert_eq!(
        fs::read(archive.join(&expected[1])).unwrap(),
        remote_at_conflict
    );
    println!("after {writes} writes: still {expected:?}, unchanged while being written");

    let long_ago = SystemTime::now() - Duration::from_secs(11 * 60);
    OpenOptions::new()
        .append(true)
        .open(&host)
        .unwrap()
        .set_times(FileTimes::new().set_modified(long_ago))
        .unwrap();
    let host_now = fs::read(&host).unwrap();
    wait_for(
        "the Mac copy to catch up once quiet",
        Duration::from_secs(60),
        || fs::read(archive.join(&expected[0])).is_ok_and(|copy| copy == host_now),
    )
    .await;
    assert_eq!(names(&archive), expected);
    println!(
        "quiet for 11 minutes: Mac copy replaced in place ({} bytes), archive {:?}",
        host_now.len(),
        names(&archive)
    );
}
