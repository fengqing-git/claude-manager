#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

use cm_platform::ProcessIdentity;
use cm_proto::CrewJobState;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::tests::{Fixture, fixture};
use crate::mcp::HostJobs;

/// A `host` connection's jobs folder of `owner`, written as cm-hostctl and the daemon do.
pub(in crate::crew) async fn connection(fixture: &Fixture, owner: Value) -> (PathBuf, String) {
    let instances = fixture.root.join("jobs-instances");
    if fixture.crew.host_jobs().is_none() {
        let host = HostJobs::new(Some(instances.clone()), None);
        // What a daemon before this one left running is ended first; these records are not that.
        host.recover().await;
        fixture.crew.bind_host_jobs(Arc::clone(&host));
    }
    let id = uuid::Uuid::now_v7().to_string();
    let folder = instances
        .join(fixture.account().to_string())
        .join("hostctl/jobs")
        .join(&id);
    fs::create_dir_all(&folder).unwrap();
    let note = json!({"callerPid": null, "session": null, "openedMs": 0, "owner": owner});
    fs::write(folder.join("connection.json"), note.to_string()).unwrap();
    (folder, id)
}

/// The record of the job `name` run by `pid`, over with `code` or still running.
fn record(folder: &Path, name: &str, pid: u32, code: Option<i32>) {
    // Recent: records of long ago are forgotten.
    record_as(folder, "job", name, pid, code, Timestamp::now());
}

/// As [`record`], with what the job ran and printed.
fn record_of(folder: &Path, name: &str, pid: u32, code: Option<i32>, command: &str, output: &str) {
    record(folder, name, pid, code);
    let path = folder.join(format!("{name}.json"));
    let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    kept["command"] = command.into();
    kept["output"] = output.into();
    fs::write(path, kept.to_string()).unwrap();
}

/// [`record`] of a command of `kind` (`job`, `detached` or `run`) started at `at`.
pub(in crate::crew) fn record_as(
    folder: &Path,
    kind: &str,
    name: &str,
    pid: u32,
    code: Option<i32>,
    at: Timestamp,
) {
    let started = ProcessIdentity::of(pid)
        .unwrap()
        .map(|identity| identity.start_time_us);
    let now = at.as_millisecond();
    let end = code
        .map(|code| json!({"endedMs": now, "code": code, "signal": null, "byConnection": false}));
    let record = json!({
        "kind": kind,
        "id": name,
        "pid": pid,
        "startUs": started,
        "command": "make build",
        "cwd": "/tmp",
        "startedMs": now,
        "log": null,
        "descendants": [],
        "output": "all good\n",
        "end": end,
        "groupGone": code.is_some(),
    });
    fs::write(folder.join(format!("{name}.json")), record.to_string()).unwrap();
}

/// A process leading its own group, ended however the test goes.
pub(in crate::crew) struct Sleeper(pub(in crate::crew) Child);

impl Sleeper {
    pub(in crate::crew) fn start() -> Self {
        let mut command = Command::new("/bin/sleep");
        command.arg("30").process_group(0);
        Self(cm_platform::spawn_std_child(&mut command).unwrap())
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn an_ended_job_of_the_lead_is_told_once_and_listed() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, id) = connection(&fixture, owner).await;
    // No process has this number.
    record(&folder, "j1", 999_999_999, Some(0));
    fixture.crew.follow_jobs().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains("Job j1 ended with exit code 0") && news.contains("make build"),
        "{news}"
    );
    fixture.crew.follow_jobs().await;
    assert!(!fixture.news().contains("Job j1"), "once");

    let jobs = fixture.crew.jobs(&fixture.project).await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, format!("{id}.j1"));
    assert_eq!(jobs[0].goal.as_deref(), Some(fixture.goal.as_str()));
    assert_eq!(jobs[0].state, CrewJobState::Exited);
    assert_eq!(jobs[0].exit_code, Some(0));
    assert_eq!(jobs[0].tail.as_deref(), Some("all good"));
    assert!(!fixture.crew.has_running_jobs(&fixture.goal));
    let missing = fixture.crew.jobs("pmissing").await.unwrap_err();
    assert_eq!(missing.code, cm_proto::ErrorCode::NotFound);
}

#[tokio::test]
async fn the_lead_is_told_a_job_without_what_looks_like_a_secret() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, _) = connection(&fixture, owner).await;
    let key = format!("ghp_{}", "a1".repeat(18));
    let command = format!("GITHUB_TOKEN={key} ./deploy.sh");
    let output = format!("starting\nAuthorization: Bearer {key}\ndeployed\n");
    record_of(&folder, "j1", 999_999_999, Some(0), &command, &output);
    fixture.crew.follow_jobs().await;
    let news = fixture.read_news().await;
    assert!(news.contains("Job j1 ended with exit code 0"), "{news}");
    assert!(!news.contains(&key), "{news}");
    assert!(
        news.contains("starting") && news.contains("deployed"),
        "{news}"
    );
    assert!(
        news.contains("looks like it holds a secret is left out"),
        "{news}"
    );
}

#[tokio::test]
async fn looks_at_the_same_time_tell_an_end_once() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, _) = connection(&fixture, owner).await;
    record(&folder, "j1", 999_999_999, Some(0));
    // As when the person stops a job while the loop looks.
    tokio::join!(fixture.crew.follow_jobs(), fixture.crew.follow_jobs());
    let news = fixture.read_news().await;
    assert_eq!(news.matches("Job j1 ended").count(), 1, "{news}");
}

#[tokio::test]
async fn a_running_job_keeps_the_lead_and_the_person_stops_it() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, id) = connection(&fixture, owner).await;
    let sleeper = Sleeper::start();
    record(&folder, "j1", sleeper.0.id(), None);
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.has_running_jobs(&fixture.goal));
    assert!(!fixture.news().contains("Job j1"));

    let key = format!("{id}.j1");
    let other = fixture.crew.stop_job("pmissing", &key).await.unwrap_err();
    assert_eq!(other.code, cm_proto::ErrorCode::NotFound);
    // Reaped as it ends, so that it does not stay as a zombie.
    let reaped = std::thread::spawn(move || {
        let mut sleeper = sleeper;
        let _ = sleeper.0.wait();
    });
    let stopped = fixture.crew.stop_job(&fixture.project, &key).await.unwrap();
    assert_eq!(stopped.state, CrewJobState::Exited);
    reaped.join().unwrap();
    assert!(!fixture.crew.has_running_jobs(&fixture.goal));
    let news = fixture.read_news().await;
    assert!(news.contains("it was stopped"), "{news}");
    let again = fixture
        .crew
        .stop_job(&fixture.project, &key)
        .await
        .unwrap_err();
    assert_eq!(again.param("reason"), Some("ended"));
}

#[tokio::test]
async fn a_job_keeps_the_computer_awake_for_its_first_hours_only() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, _) = connection(&fixture, owner).await;
    let hours_ago = |hours| Timestamp::now() - SignedDuration::from_hours(hours);
    let server = Sleeper::start();
    record_as(&folder, "job", "j1", server.0.id(), None, hours_ago(13));
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.has_running_jobs(&fixture.goal), "not idle");
    assert!(!fixture.crew.is_busy(), "a server left running");

    let build = Sleeper::start();
    record_as(&folder, "job", "j2", build.0.id(), None, hours_ago(11));
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.is_busy());
}

#[tokio::test(start_paused = true)]
async fn a_members_job_shows_its_task_and_its_wait_needs_it_detached() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Front").await;
    let (folder, _) = connection(&fixture, json!({"kind": "member", "task": task})).await;
    let sleeper = Sleeper::start();
    record(&folder, "j1", sleeper.0.id(), None);
    let jobs = fixture.crew.jobs(&fixture.project).await.unwrap();
    assert_eq!(jobs[0].task.as_deref(), Some(task.as_str()));
    assert_eq!(jobs[0].state, CrewJobState::Running);
    let error = fixture
        .member(&task, "wait", json!({"job": "j1"}))
        .await
        .unwrap_err();
    assert!(error.contains("detached: true"), "{error}");
    let answer = fixture
        .member(&task, "wait", json!({"after_minutes": 5}))
        .await
        .unwrap();
    assert!(
        answer["warning"].as_str().unwrap().contains("j1"),
        "{answer}"
    );
    // A member's job does not keep the lead.
    fixture.crew.follow_jobs().await;
    assert!(!fixture.crew.has_running_jobs(&fixture.goal));
}

#[tokio::test]
async fn erasing_everything_keeps_only_what_still_runs() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, _) = connection(&fixture, owner).await;
    let sleeper = Sleeper::start();
    record(&folder, "j1", 999_999_999, Some(0));
    record(&folder, "j2", sleeper.0.id(), None);
    fixture.crew.jobs_erased().await;
    assert!(!folder.join("j1.json").exists());
    assert!(folder.join("j2.json").exists());
}
