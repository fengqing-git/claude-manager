#![allow(clippy::unwrap_used)]

use super::*;
use crate::shell::command::{Priority, is_alive};

fn jobs() -> Jobs {
    Jobs::new(Processes::default(), None)
}

fn start(script: &str) -> StartRequest {
    StartRequest {
        script: script.to_owned(),
        cwd: std::env::temp_dir(),
        env: Vec::new(),
        is_detached: false,
        priority: Priority::Normal,
        slot: None,
    }
}

#[tokio::test]
async fn a_job_holds_its_build_slot_until_it_ends() {
    use crate::build_slots::{BuildRequest, BuildSlots, SlotError};

    let folder = tempfile::tempdir().unwrap();
    let slots = BuildSlots::new(folder.path().to_owned(), "A".to_owned());
    let none = BuildRequest::default();
    let _other = slots.take(&none).await.unwrap();
    let jobs = jobs();
    jobs.start(StartRequest {
        priority: Priority::Low,
        slot: Some(slots.take(&none).await.unwrap()),
        ..start("sleep 30")
    })
    .await
    .unwrap();
    assert!(matches!(
        slots.clone().waiting(Duration::ZERO).take(&none).await,
        Err(SlotError::Busy { .. })
    ));
    jobs.signal("j1", JobSignal::Kill).unwrap();
    assert!(
        slots
            .waiting(Duration::from_secs(5))
            .take(&none)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn reads_new_output_as_it_arrives_and_the_exit_code() {
    let jobs = jobs();
    let job = jobs
        .start(start("echo one; sleep 0.3; echo two; exit 4"))
        .await
        .unwrap();
    assert_eq!(job.id, "j1");
    let first = jobs
        .read("j1", None, 1024, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(first.chunk.text, "one\n");
    let mut rest = String::new();
    let state = loop {
        let read = jobs
            .read("j1", None, 1024, Duration::from_secs(5))
            .await
            .unwrap();
        rest.push_str(&read.chunk.text);
        if read.state != JobState::Running && read.chunk.text.is_empty() {
            break read.state;
        }
    };
    assert_eq!(rest, "two\n");
    assert_eq!(state, JobState::Exited(Exit::Code(4)));
}

#[tokio::test]
async fn takes_input_and_stops_on_request() {
    let jobs = jobs();
    jobs.start(start("cat")).await.unwrap();
    jobs.write("j1", Some("hello\n"), false).await.unwrap();
    let read = jobs
        .read("j1", None, 1024, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(read.chunk.text, "hello\n");
    jobs.signal("j1", JobSignal::Terminate).unwrap();
    let read = jobs
        .read("j1", None, 1024, Duration::from_secs(5))
        .await
        .unwrap();
    assert!(matches!(read.state, JobState::Exited(_)));
    assert!(matches!(
        jobs.write("d1", Some("x"), false).await,
        Err(JobError::NoInput(_))
    ));
}

/// Runs `script` until it is ready, sends it `signal` if any, and says how it ended to another
/// connection too, when it is detached.
async fn end_of(script: &str, signal: Option<JobSignal>, is_detached: bool) -> JobState {
    let folder = tempfile::tempdir().unwrap();
    let store = || Some(DetachedStore::new(folder.path().to_owned()));
    let jobs = Jobs::new(Processes::default(), store());
    let job = jobs
        .start(StartRequest {
            is_detached,
            ..start(script)
        })
        .await
        .unwrap();
    let wait = Duration::from_secs(10);
    let ready = jobs.read(&job.id, None, 1024, wait).await.unwrap();
    assert_eq!(ready.chunk.text, "ready\n");
    if let Some(signal) = signal {
        jobs.signal(&job.id, signal).unwrap();
    }
    let state = loop {
        let read = jobs.read(&job.id, None, 1024, wait).await.unwrap();
        if read.state != JobState::Running {
            break read.state;
        }
    };
    if is_detached {
        let later = Jobs::new(Processes::default(), store());
        let read = later.read(&job.id, None, 1024, wait).await.unwrap();
        assert_eq!(read.state, state, "a later connection hears the same");
    }
    state
}

#[tokio::test]
async fn a_job_told_to_stop_is_stopped_whatever_code_it_leaves_with() {
    let caught =
        |code: u8| format!("trap 'exit {code}' TERM INT; echo ready; while :; do sleep 0.05; done");
    let failing = "echo ready; sleep 0.3; exit 1";
    for is_detached in [false, true] {
        for signal in [JobSignal::Terminate, JobSignal::Interrupt] {
            let state = end_of(&caught(1), Some(signal), is_detached).await;
            assert_eq!(state, JobState::Stopped(1), "{signal:?} {is_detached}");
        }
        assert_eq!(
            end_of(&caught(0), Some(JobSignal::Terminate), is_detached).await,
            JobState::Exited(Exit::Code(0)),
            "it was done, or left in good order"
        );
        assert_eq!(
            end_of(failing, None, is_detached).await,
            JobState::Exited(Exit::Code(1)),
            "nobody told it to stop"
        );
    }
}

#[test]
fn a_job_that_went_on_after_it_was_told_to_stop_ends_in_its_own_way() {
    let failed = |after| ended(Exit::Code(1), Some(after));
    for soon in [Duration::ZERO, Duration::from_secs(5), HEEDS_WITHIN] {
        assert_eq!(failed(soon), JobState::Stopped(1));
    }
    let later = HEEDS_WITHIN + Duration::from_secs(1);
    assert_eq!(failed(later), JobState::Exited(Exit::Code(1)));
}

#[tokio::test]
async fn a_detached_job_that_did_not_heed_the_stop_and_failed_later_has_failed() {
    let folder = tempfile::tempdir().unwrap();
    let store = DetachedStore::new(folder.path().to_owned());
    let jobs = Jobs::new(Processes::default(), Some(store.clone()));
    // It takes no notice of being told, and goes on until its work is there.
    let script = "trap '' TERM; echo ready; while [ ! -e go ]; do sleep 0.05; done; exit 1";
    let job = jobs
        .start(StartRequest {
            is_detached: true,
            cwd: folder.path().to_owned(),
            ..start(script)
        })
        .await
        .unwrap();
    let wait = Duration::from_secs(10);
    let ready = jobs.read(&job.id, None, 1024, wait).await.unwrap();
    assert_eq!(ready.chunk.text, "ready\n");
    jobs.signal(&job.id, JobSignal::Terminate).unwrap();
    // Ten minutes go by.
    let told = store.find(job.pid).unwrap().log.with_extension("stop");
    let told = std::fs::File::options().write(true).open(told).unwrap();
    told.set_modified(SystemTime::now() - Duration::from_secs(600))
        .unwrap();
    std::fs::write(folder.path().join("go"), "").unwrap();
    let state = loop {
        let read = jobs.read(&job.id, None, 1024, wait).await.unwrap();
        if read.state != JobState::Running {
            break read.state;
        }
    };
    assert_eq!(state, JobState::Exited(Exit::Code(1)));
}

#[tokio::test]
async fn stops_everything_with_the_connection() {
    let processes = Processes::default();
    let jobs = Jobs::new(processes.clone(), None);
    let job = jobs.start(start("sleep 30")).await.unwrap();
    processes.stop_all();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!is_alive(job.pid));
    assert!(matches!(
        jobs.start(StartRequest {
            is_detached: true,
            ..start("true")
        })
        .await,
        Err(JobError::NoStateFolder)
    ));
}
