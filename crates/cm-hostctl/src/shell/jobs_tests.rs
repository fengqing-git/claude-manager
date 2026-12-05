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
