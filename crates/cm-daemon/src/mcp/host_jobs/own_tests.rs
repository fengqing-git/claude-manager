#![allow(clippy::unwrap_used)]

use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_platform::ProcessIdentity;

use super::super::alive::{Alive, ByGroup};
use super::super::own_follow::is_unreaped;
use super::super::record::{ProcessMark, set_marker};
use super::super::types::{HostJobKey, HostJobState};
use super::*;

fn registry(dir: &Path) -> Arc<HostJobs> {
    HostJobs::new(Some(dir.join("instances")), None)
}

fn member(task: &str) -> JobOwner {
    JobOwner::Member {
        task: task.to_owned(),
    }
}

fn starting(owner: &JobOwner, cwd: &Path, command: &str) -> OwnStart {
    OwnStart {
        owner: owner.clone(),
        command: command.to_owned(),
        cwd: cwd.to_owned(),
        env: vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())],
    }
}

/// The folder of the daemon's own records of a connection, and their logs'.
fn own_folders(dir: &Path, connection: &str) -> (PathBuf, PathBuf) {
    let own = dir.join("crew-jobs");
    (own.join("jobs").join(connection), own.join("logs"))
}

/// An ended command's record of the daemon's own, with its log.
fn ended(folder: &Path, logs: &Path, number: u32, started_ms: u64) -> PathBuf {
    let log = logs.join(format!("{number}.log"));
    fs::write(&log, "done\n").unwrap();
    fs::write(log.with_extension("exit"), "0\n").unwrap();
    let record = Record {
        kind: RecordKind::Detached,
        id: format!("d{number}"),
        pid: 999_999,
        start_us: Some(1),
        command: "make".to_owned(),
        cwd: "/tmp".to_owned(),
        started_ms,
        log: Some(log.clone()),
        descendants: Vec::new(),
        output: String::new(),
        end: None,
        group_gone: true,
    };
    write_json(&record_path(folder, &format!("d{number}")), &record).unwrap();
    log
}

fn shell(script: &str) -> u32 {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", script]).process_group(0);
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    pid
}

fn is_gone(pid: u32) -> bool {
    ProcessIdentity::of(pid).unwrap().is_none()
}

async fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The job once its shell ended.
async fn ended_job(jobs: &Arc<HostJobs>, key: &HostJobKey) -> HostJob {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let job = jobs.job(key).await;
        if let Some(job) = job.filter(|job| job.state != HostJobState::Running) {
            return job;
        }
        assert!(Instant::now() < deadline, "timed out");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until the shell of an ended job is reaped. What it left running is in its record by then:
/// whoever read that a moment before may miss it.
async fn is_reaped(dir: &Path, key: &HostJobKey) {
    let (folder, _) = own_folders(dir, &key.connection);
    let record: Record = read_json(&record_path(&folder, &key.name)).unwrap();
    let start_us = record.start_us.unwrap();
    until(|| (!is_unreaped(record.pid, start_us)).then_some(())).await;
}

async fn pid_in(path: &Path) -> u32 {
    until(|| {
        let text = fs::read_to_string(path).ok()?;
        text.ends_with('\n').then(|| text.trim().parse().ok())?
    })
    .await
}

#[tokio::test]
async fn what_ended_jobs_left_running_counts_toward_the_most_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let owner = member("t1");
    let mut keys = Vec::new();
    for _ in 0..MAX_OWN_RUNNING {
        let job = jobs.start_own(starting(&owner, dir.path(), "sleep 30 &"));
        keys.push(job.await.unwrap().key);
    }
    // Their shells end at once; what they put in the background runs on.
    for key in &keys {
        ended_job(&jobs, key).await;
        is_reaped(dir.path(), key).await;
        let job = jobs.job(key).await.unwrap();
        assert!(job.is_lingering, "{job:?}");
    }
    let refused = jobs.start_own(starting(&owner, dir.path(), "exit 0")).await;
    assert!(
        matches!(refused, Err(OwnStartError::TooMany(MAX_OWN_RUNNING))),
        "{refused:?}"
    );
    for key in &keys {
        jobs.stop(key).await.unwrap();
    }
    jobs.start_own(starting(&owner, dir.path(), "exit 0"))
        .await
        .unwrap();
}

#[tokio::test]
async fn what_a_job_left_running_is_still_its_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let marker = dir.path().join("server");
    let command = format!("sleep 30 & echo $! > '{}'", marker.display());
    let job = jobs
        .start_own(starting(&member("t1"), dir.path(), &command))
        .await
        .unwrap();
    let server = pid_in(&marker).await;
    let (folder, _) = own_folders(dir.path(), &job.key.connection);
    let path = record_path(&folder, &job.key.name);
    until(|| {
        let record: Record = read_json(&path)?;
        record
            .descendants
            .iter()
            .any(|mark| mark.pid == server)
            .then_some(())
    })
    .await;

    // A daemon that starts again cannot tell its group from another's.
    let restarted = registry(dir.path());
    let found = ended_job(&restarted, &job.key).await;
    assert!(found.is_lingering, "{found:?}");
    restarted.stop(&job.key).await.unwrap();
    until(|| is_gone(server).then_some(())).await;
    // Its group was seen left empty: its number is not taken for the job's any more.
    until(|| read_json::<Record>(&path)?.group_gone.then_some(())).await;
}

#[tokio::test]
async fn a_service_a_job_started_for_the_person_is_not_the_jobs_to_count_or_stop() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    // As `tmux new -d` or `git commit -S` start theirs: in a session of its own, which launchd
    // takes over once the program that started it ends.
    fs::write(
        dir.path().join("service.pl"),
        "use POSIX;\nif (fork) { sleep 1; exit }\nPOSIX::setsid();\n\
         open(my $out, '>', $ARGV[0]) or die;\nprint $out \"$$\\n\";\nclose $out;\nsleep 30;\n",
    )
    .unwrap();
    let job = jobs
        .start_own(starting(
            &member("t1"),
            dir.path(),
            "/usr/bin/perl service.pl service",
        ))
        .await
        .unwrap();
    let service = pid_in(&dir.path().join("service")).await;
    let (folder, _) = own_folders(dir.path(), &job.key.connection);
    let path = record_path(&folder, &job.key.name);
    // Seen as the job's while what started it runs.
    until(|| {
        let record: Record = read_json(&path)?;
        record
            .descendants
            .iter()
            .any(|mark| mark.pid == service)
            .then_some(())
    })
    .await;

    let ended = ended_job(&jobs, &job.key).await;
    assert!(!ended.is_lingering, "{ended:?}");
    assert!(matches!(
        jobs.stop(&job.key).await,
        Err(super::super::types::StopJobError::NotRunning)
    ));
    until(|| {
        let record: Record = read_json(&path)?;
        record.descendants.is_empty().then_some(())
    })
    .await;
    assert!(!is_gone(service), "it runs on");
    let restarted = registry(dir.path());
    assert!(!ended_job(&restarted, &job.key).await.is_lingering);

    let start_us = ProcessIdentity::of(service)
        .unwrap()
        .map(|identity| identity.start_time_us);
    Alive::of(service, start_us, &[], ByGroup::No).end(Duration::from_secs(1));
}

#[tokio::test]
async fn a_group_that_took_the_number_of_a_jobs_shell_is_not_the_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let first = jobs
        .start_own(starting(&member("t1"), dir.path(), "exit 0"))
        .await
        .unwrap();
    ended_job(&jobs, &first.key).await;
    // Another program's group whose leader ended, under the number a job's shell had: the job's
    // follower never noted its own group left empty.
    let (one, two) = (dir.path().join("one"), dir.path().join("two"));
    let leader = shell(&format!(
        "sleep 30 & echo $! > '{}'; sleep 30 & echo $! > '{}'",
        one.display(),
        two.display()
    ));
    let (one, two) = (pid_in(&one).await, pid_in(&two).await);
    until(|| is_gone(leader).then_some(())).await;
    let (folder, _) = own_folders(dir.path(), &first.key.connection);
    let mut record: Record = read_json(&record_path(&folder, &first.key.name)).unwrap();
    record.id = "d9".to_owned();
    record.pid = leader;
    record.start_us = Some(1);
    record.log = None;
    record.descendants = Vec::new();
    record.group_gone = false;
    write_json(&record_path(&folder, "d9"), &record).unwrap();
    let key = HostJobKey {
        connection: first.key.connection.clone(),
        name: "d9".to_owned(),
    };

    let job = jobs.job(&key).await.unwrap();
    assert!(!job.is_lingering, "{job:?}");
    assert!(matches!(
        jobs.stop(&key).await,
        Err(super::super::types::StopJobError::NotRunning)
    ));
    assert!(!is_gone(one) && !is_gone(two), "left alone");

    // While something the job's follower noted is in it, the group is the job's.
    let start_us = ProcessIdentity::of(one).unwrap().unwrap().start_time_us;
    record.descendants = vec![ProcessMark { pid: one, start_us }];
    write_json(&record_path(&folder, "d9"), &record).unwrap();
    assert!(jobs.job(&key).await.unwrap().is_lingering);
    jobs.stop(&key).await.unwrap();
    until(|| (is_gone(one) && is_gone(two)).then_some(())).await;
}

#[tokio::test]
async fn only_a_members_latest_jobs_are_kept_with_their_logs() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let owner = member("t1");
    let first = jobs
        .start_own(starting(&owner, dir.path(), "exit 0"))
        .await
        .unwrap();
    ended_job(&jobs, &first.key).await;
    jobs.mark_reported(&first.key).await;
    let (folder, logs) = own_folders(dir.path(), &first.key.connection);
    let now = now_ms();
    let mut logs_of = Vec::new();
    for number in 2..=55 {
        logs_of.push(ended(&folder, &logs, number, now));
        // Its end was not passed on yet.
        if number != 4 {
            set_marker(&folder, &format!("d{number}"), Marker::Reported).unwrap();
        }
    }
    // One that still runs.
    let running = shell("sleep 30");
    let mut record: Record = read_json(&record_path(&folder, "d3")).unwrap();
    record.pid = running;
    record.start_us = ProcessIdentity::of(running)
        .unwrap()
        .map(|identity| identity.start_time_us);
    write_json(&record_path(&folder, "d3"), &record).unwrap();

    jobs.start_own(starting(&owner, dir.path(), "exit 0"))
        .await
        .unwrap();
    let kept: Vec<String> = records(&folder).into_iter().map(|(name, _)| name).collect();
    for gone in ["d1", "d2", "d5", "d6"] {
        assert!(!kept.contains(&gone.to_owned()), "{gone} in {kept:?}");
    }
    for left in ["d3", "d4", "d7", "d55", "d56"] {
        assert!(kept.contains(&left.to_owned()), "{left} not in {kept:?}");
    }
    assert_eq!(kept.len(), 52);
    for (number, log) in (2..).zip(&logs_of) {
        let is_gone = [2, 5, 6].contains(&number);
        assert_eq!(!log.exists(), is_gone, "{}", log.display());
        assert_eq!(!log.with_extension("exit").exists(), is_gone);
    }
    let first_log = first.log.unwrap();
    assert!(!first_log.exists() && !first_log.with_extension("exit").exists());
    Alive::of(running, record.start_us, &[], ByGroup::No).end(Duration::from_secs(1));
}

#[tokio::test]
async fn an_ended_job_is_forgotten_with_its_log() {
    let dir = tempfile::tempdir().unwrap();
    let jobs = registry(dir.path());
    let owner = member("t1");
    let first = jobs
        .start_own(starting(&owner, dir.path(), "exit 0"))
        .await
        .unwrap();
    let (folder, logs) = own_folders(dir.path(), &first.key.connection);
    let long_ago = now_ms() - 8 * 24 * 3600 * 1000;
    let old = ended(&folder, &logs, 2, long_ago);
    // When its shell wrote how it ended.
    let week_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 24 * 3600);
    fs::File::options()
        .write(true)
        .open(old.with_extension("exit"))
        .unwrap()
        .set_modified(week_ago)
        .unwrap();
    let recent = ended(&folder, &logs, 3, now_ms());
    // Not a log of its own: left alone.
    let elsewhere = dir.path().join("elsewhere.log");
    fs::write(&elsewhere, "mine\n").unwrap();
    let mut other: Record = read_json(&record_path(&folder, "d3")).unwrap();
    other.id = "d4".to_owned();
    other.log = Some(elsewhere.clone());
    write_json(&record_path(&folder, "d4"), &other).unwrap();

    jobs.list().await;
    assert!(!record_path(&folder, "d2").exists());
    assert!(!old.exists() && !old.with_extension("exit").exists());
    assert!(recent.exists());

    // Everything was erased: the logs of what ended go too.
    ended_job(&jobs, &first.key).await;
    jobs.forget_ended().await;
    assert!(!recent.exists() && !recent.with_extension("exit").exists());
    assert!(!first.log.unwrap().exists());
    assert!(elsewhere.exists(), "only its own logs");
}

#[test]
fn of_a_full_folder_the_newest_records_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).unwrap();
    for number in 1..=600 {
        ended(dir.path(), &logs, number, 1);
    }
    let read: Vec<String> = records(dir.path())
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let newest: Vec<String> = (89..=600)
        .rev()
        .map(|number| format!("d{number}"))
        .collect();
    assert_eq!(read, newest);
}
