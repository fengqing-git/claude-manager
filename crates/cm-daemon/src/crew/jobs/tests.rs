#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;

use cm_platform::ProcessIdentity;
use cm_proto::{CrewJobState, CrewTaskState};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::engine::{End, Output};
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
    assert!(!jobs[0].is_stopped);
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
    assert!(stopped.is_stopped, "it did not fail by itself");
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

    // Starting another does not keep it awake again while the first one runs.
    let build = Sleeper::start();
    record_as(&folder, "job", "j2", build.0.id(), None, hours_ago(11));
    fixture.crew.follow_jobs().await;
    assert!(!fixture.crew.is_busy(), "the hours count from the earliest");

    // Nor after the first one ends while the other runs on.
    drop(server);
    fixture.crew.follow_jobs().await;
    assert!(!fixture.crew.is_busy(), "the same stretch");

    // Once none runs, the next one has its first hours.
    drop(build);
    fixture.crew.follow_jobs().await;
    assert!(!fixture.crew.has_running_jobs(&fixture.goal));
    let next = Sleeper::start();
    record_as(&folder, "job", "j3", next.0.id(), None, hours_ago(1));
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.is_busy(), "a new stretch");
}

#[tokio::test]
async fn a_job_started_late_and_left_alone_does_not_keep_the_computer_awake_longer() {
    let fixture = fixture().await;
    let owner = json!({"kind": "lead", "goal": fixture.goal});
    let (folder, _) = connection(&fixture, owner).await;
    let hours_ago = |hours| Timestamp::now() - SignedDuration::from_hours(hours);
    let later = |hours| Timestamp::now() + SignedDuration::from_hours(hours);
    let first = Sleeper::start();
    record_as(&folder, "job", "j1", first.0.id(), None, hours_ago(11));
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.is_busy());

    // In its eleventh hour another starts, and the first one is stopped.
    let second = Sleeper::start();
    record_as(&folder, "job", "j2", second.0.id(), None, Timestamp::now());
    fixture.crew.follow_jobs().await;
    drop(first);
    fixture.crew.follow_jobs().await;
    assert!(fixture.crew.has_running_jobs(&fixture.goal));
    let goal = &fixture.goal;
    assert!(fixture.crew.has_job_keeping_awake(goal, later(0)));
    assert!(
        !fixture.crew.has_job_keeping_awake(goal, later(2)),
        "twelve hours from the stretch's start, not from the second job's"
    );
    drop(second);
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

/// A member's task with its folder there, its run played, and this computer's jobs bound. Its
/// program said it runs commands in no sandbox, as Codex over its app server says.
pub(in crate::crew) async fn at_work(
    fixture: &Fixture,
    member: &str,
) -> (String, crate::crew::tests::play::Played) {
    connection(fixture, json!({"kind": "lead", "goal": fixture.goal})).await;
    let (task, run) = fixture.playing(member).await;
    run.say(Output::Sandboxed(false)).await;
    said_sandbox(fixture, &task, false).await;
    let view = fixture.view(&task).await;
    let folder = view
        .worktree
        .unwrap_or_else(|| fixture.repo.display().to_string());
    fs::create_dir_all(folder).unwrap();
    (task, run)
}

/// Once the crew heard the task's program say whether it runs commands in a sandbox.
pub(in crate::crew) async fn said_sandbox(fixture: &Fixture, task: &str, is_sandboxed: bool) {
    for _ in 0..400 {
        let is_unsandboxed = fixture
            .crew
            .state()
            .tasks
            .get(task)
            .is_some_and(|task| task.live.is_unsandboxed);
        if is_unsandboxed != is_sandboxed {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("the crew never heard of the sandbox");
}

/// The next message to the run, within a while.
async fn told(run: &mut crate::crew::tests::play::Played) -> String {
    let heard = tokio::time::timeout(std::time::Duration::from_secs(20), run.message()).await;
    heard.expect("a message comes").1
}

/// The job once it no longer runs.
async fn ended(fixture: &Fixture, task: &str, id: &str) -> cm_proto::CrewJob {
    for _ in 0..400 {
        let jobs = fixture.crew.jobs(&fixture.project).await.unwrap();
        let found = jobs
            .into_iter()
            .find(|job| job.task.as_deref() == Some(task) && job.id.ends_with(&format!(".{id}")));
        if let Some(job) = found.filter(|job| job.state != CrewJobState::Running) {
            return job;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("job {id} never ended");
}

#[tokio::test]
async fn a_members_job_runs_past_its_turn_and_its_end_wakes_it() {
    let fixture = fixture().await;
    let (task, mut run) = at_work(&fixture, "Codex").await;
    let answer = fixture
        .member(
            &task,
            "job",
            json!({"command": "echo started; sleep 1; echo finished; exit 3"}),
        )
        .await
        .unwrap();
    assert_eq!(answer["id"], "d1", "{answer}");
    let pid = u32::try_from(answer["pid"].as_u64().unwrap()).unwrap();
    // Apart from the member's process group: what ends that leaves it running.
    let identity = ProcessIdentity::of(pid).unwrap().unwrap();
    assert_eq!(identity.process_group, pid);
    let log = answer["log"].as_str().unwrap().to_owned();

    let read = fixture.lead("read", json!({"task": task})).await.unwrap();
    let job = &read["jobs"][0];
    assert_eq!(job["id"], "d1", "{read}");
    assert_eq!(job["pid"], pid);
    assert_eq!(job["log"], log.as_str());

    let job = ended(&fixture, &task, "d1").await;
    assert_eq!(job.exit_code, Some(3));
    assert_eq!(job.pid, Some(pid));
    assert!(fs::read_to_string(&log).unwrap().contains("finished"));
    fixture.crew.follow_jobs().await;
    // A member that reads only between turns gets it as its turn ends.
    run.turn_ended("Still at it.").await;
    let text = told(&mut run).await;
    assert!(
        text.contains("your background job d1")
            && text.contains("exit code 3")
            && text.contains("finished"),
        "{text}"
    );
    fixture.crew.follow_jobs().await;
    assert!(run.is_quiet(), "told once");
}

#[tokio::test]
async fn a_member_waiting_for_its_job_is_woken_once() {
    let fixture = fixture().await;
    let (task, mut run) = at_work(&fixture, "Codex").await;
    fixture
        .member(&task, "job", json!({"command": "sleep 1"}))
        .await
        .unwrap();
    let answer = fixture
        .member(&task, "wait", json!({"job": "d1"}))
        .await
        .unwrap();
    assert!(answer["waiting_for"].is_string(), "{answer}");
    run.turn_ended("Waiting for it.").await;
    ended(&fixture, &task, "d1").await;
    fixture.crew.follow_jobs().await;
    fixture.crew.check_waits().await;
    fixture.crew.follow_jobs().await;
    let text = told(&mut run).await;
    assert!(text.contains("what you waited for"), "{text}");
    assert!(
        run.is_quiet(),
        "its wait tells it, the job's end does not again"
    );
}

#[tokio::test]
async fn a_member_stops_its_own_job_only() {
    let fixture = fixture().await;
    let (task, mut run) = at_work(&fixture, "Codex").await;
    let answer = fixture
        .member(&task, "job", json!({"op": "start", "command": "sleep 30"}))
        .await
        .unwrap();
    assert_eq!(answer["state"], "running", "{answer}");
    let (other, _other_run) = at_work(&fixture, "Codex").await;
    let error = fixture
        .member(&other, "job", json!({"op": "stop", "id": "d1"}))
        .await
        .unwrap_err();
    assert!(error.contains("no such job"), "{error}");
    let listed = fixture.member(&other, "job", json!({})).await.unwrap();
    assert_eq!(listed["jobs"], json!([]));

    let listed = fixture
        .member(&task, "job", json!({"op": "list"}))
        .await
        .unwrap();
    assert_eq!(listed["jobs"][0]["state"], "running", "{listed}");
    let stopped = fixture
        .member(&task, "job", json!({"op": "stop", "id": "d1"}))
        .await
        .unwrap();
    assert!(
        stopped["how"].as_str().unwrap().contains("stopped"),
        "{stopped}"
    );
    let read = fixture.lead("read", json!({"task": task})).await.unwrap();
    assert_eq!(read["jobs"][0]["was_stopped"], true, "{read}");
    fixture.crew.follow_jobs().await;
    assert!(run.is_quiet(), "it stopped it itself");

    let refused = fixture
        .member(&task, "job", json!({"op": "start", "command": "  "}))
        .await
        .unwrap_err();
    assert!(refused.contains("needs the command"), "{refused}");
}

#[tokio::test]
async fn closing_a_task_stops_its_jobs_and_being_done_does_not() {
    let fixture = fixture().await;
    let (task, run) = at_work(&fixture, "Codex").await;
    fixture
        .member(&task, "job", json!({"command": "sleep 30"}))
        .await
        .unwrap();
    let report = json!({"outcome": "succeeded", "summary": "Built."});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("Built.").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    fixture.crew.follow_jobs().await;
    let jobs = fixture.crew.jobs(&fixture.project).await.unwrap();
    let job = jobs.iter().find(|job| job.task.as_deref() == Some(&task));
    assert_eq!(
        job.map(|job| job.state),
        Some(CrewJobState::Running),
        "the lead may still send a done task on"
    );

    fixture
        .lead("close", json!({"task": task, "how": "accepted"}))
        .await
        .unwrap();
    let pid = ended(&fixture, &task, "d1").await.pid.unwrap();
    let mut is_gone = false;
    for _ in 0..200 {
        is_gone = ProcessIdentity::of(pid).unwrap().is_none();
        if is_gone {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(is_gone, "its process is gone");
    fixture.crew.follow_jobs().await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
}

#[tokio::test]
async fn a_tasks_jobs_end_before_it_is_merged() {
    let fixture = fixture().await;
    let (task, run) = at_work(&fixture, "Codex").await;
    fixture
        .member(&task, "job", json!({"command": "sleep 30"}))
        .await
        .unwrap();
    let report = json!({"outcome": "succeeded", "summary": "Built."});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("Built.").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    fixture.crew.follow_jobs().await;
    let jobs = fixture.crew.jobs(&fixture.project).await.unwrap();
    let job = jobs.iter().find(|job| job.task.as_deref() == Some(&task));
    let pid = job.and_then(|job| job.pid).unwrap();

    let gate = fixture.places.close_gate();
    let crew = Arc::clone(&fixture.crew);
    let (goal, merged) = (fixture.goal.clone(), json!({"tasks": [task]}));
    let merging = tokio::spawn(async move { crew.call_lead_tool(&goal, "merge", merged).await });
    let mut is_gone = false;
    for _ in 0..400 {
        is_gone = ProcessIdentity::of(pid).unwrap().is_none();
        if is_gone {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(is_gone, "its job ended first");
    assert!(!merging.is_finished(), "the merge waits for it");
    gate.add_permits(1);
    let merged = merging.await.unwrap().unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
}

#[tokio::test]
async fn a_member_in_its_own_linux_is_sent_to_the_host_server() {
    let fixture = fixture().await;
    let (task, _run) = at_work(&fixture, "Front").await;
    let error = fixture
        .member(&task, "job", json!({"command": "make"}))
        .await
        .unwrap_err();
    assert!(
        error.contains("job_start") && error.contains("detached"),
        "{error}"
    );
}

#[tokio::test]
async fn a_member_in_a_sandbox_starts_no_job_outside_it() {
    let fixture = fixture().await;
    let (task, _run) = at_work(&fixture, "Codex").await;
    fixture
        .crew
        .edit(&task, |task| task.live.is_restricted = true);
    let error = fixture
        .member(&task, "job", json!({"command": "make"}))
        .await
        .unwrap_err();
    assert!(error.contains("sandbox"), "{error}");
    let listed = fixture.member(&task, "job", json!({})).await.unwrap();
    assert_eq!(listed["jobs"], json!([]));
}

#[tokio::test]
async fn an_account_members_detached_host_job_wakes_it_as_well() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let (folder, _) = connection(&fixture, json!({"kind": "member", "task": task})).await;
    // No process has this number: it ended, and its shell wrote how beside its log.
    record_as(
        &folder,
        "detached",
        "d1",
        999_999_999,
        None,
        Timestamp::now(),
    );
    let logs = folder.parent().unwrap().parent().unwrap().join("logs");
    fs::create_dir_all(&logs).unwrap();
    let log = logs.join("d1.log");
    fs::write(&log, "linking\nlinked\n").unwrap();
    fs::write(log.with_extension("exit"), "2\n").unwrap();
    let path = folder.join("d1.json");
    let mut kept: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    kept["log"] = log.display().to_string().into();
    fs::write(path, kept.to_string()).unwrap();

    fixture.crew.follow_jobs().await;
    run.turn_ended("Still at it.").await;
    let text = told(&mut run).await;
    assert!(
        text.contains("your background job d1")
            && text.contains("exit code 2")
            && text.contains("linked"),
        "{text}"
    );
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
