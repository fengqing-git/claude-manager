//! Which conversations are open and Linux's own listing: one long-lived helper per boot
//! answers them, and the one-shot commands whenever it cannot.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_instance::{
    ClearedScratch, InstanceError, InstanceState, ListedTranscript, StopCause, TranscriptListing,
};

use crate::fixture::Fixture;
use crate::is_done;

const SESSION: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
/// What the fake guest records of the one-shot commands.
const ONE_SHOT_OPEN: &str = "def show_open():";
const ONE_SHOT_LIST: &str = "def known_transcripts():";
/// Past the minute after a failure in which no new helper starts.
const PAST_REST: Duration = Duration::from_secs(61);

async fn running_with(configure: impl FnOnce(&mut cm_instance::InstanceSpec)) -> Fixture {
    let fixture = Fixture::with(configure);
    {
        let mut os = fixture.hypervisor.os.lock().unwrap();
        os.provisioned = true;
        os.open_conversations = vec![format!(
            r#"{{"pid": 4100, "sessionId": "{SESSION}", "status": "busy"}}"#
        )];
        os.guest_listing = Some(format!(
            "{{\"session\":\"{SESSION}\"}}\n{{\"done\":true,\"partial\":false}}\n"
        ));
    }
    let fixture = fixture.ready().await;
    fixture.wait_for(is_done).await;
    fixture
}

async fn running() -> Fixture {
    running_with(|_| {}).await
}

fn counts(fixture: &Fixture) -> (usize, usize, usize, usize) {
    let os = fixture.hypervisor.os.lock().unwrap();
    (
        os.query_helpers,
        os.query_helper_requests,
        os.count(ONE_SHOT_OPEN),
        os.count(ONE_SHOT_LIST),
    )
}

async fn assert_open(fixture: &Fixture) {
    let open = fixture.runtime.open_conversations().await.unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].pid, 4100);
    assert_eq!(open[0].session, SESSION);
    assert!(open[0].busy);
}

fn assert_listing(listing: &TranscriptListing) {
    assert_eq!(
        listing.transcripts,
        [ListedTranscript::Same {
            session: SESSION.into()
        }]
    );
    assert!(!listing.is_partial);
}

async fn wait_until(condition: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the condition was reached in time");
}

#[tokio::test]
async fn one_helper_answers_the_open_check_and_the_listing_without_counting_as_activity() {
    let fixture = running().await;
    let (open, listing) = tokio::join!(
        fixture.runtime.open_conversations(),
        fixture.runtime.list_conversations(&[]),
    );
    assert_eq!(open.unwrap().len(), 1);
    assert_listing(&listing.unwrap());
    for _ in 0..3 {
        assert_open(&fixture).await;
    }
    assert_eq!(counts(&fixture), (1, 5, 0, 0), "no one-shot command ran");
    assert!(fixture.runtime.activity().borrow().is_idle());
    assert_eq!(fixture.hypervisor.os.lock().unwrap().query_helpers_ended, 0);
}

#[tokio::test]
async fn a_helper_that_cannot_start_leaves_its_question_to_the_one_shot_command() {
    let fixture = running().await;
    fixture.hypervisor.os.lock().unwrap().query_helper_failures = 1;
    tokio::time::pause();
    assert_open(&fixture).await;
    assert_listing(&fixture.runtime.list_conversations(&[]).await.unwrap());
    assert_eq!(
        counts(&fixture),
        (1, 0, 1, 1),
        "for a minute after the failed start, questions go one-shot"
    );
    tokio::time::advance(PAST_REST).await;
    assert_open(&fixture).await;
    assert_eq!(counts(&fixture), (2, 1, 1, 1), "then a new helper answers");
}

#[tokio::test]
async fn a_helper_that_answers_nonsense_is_dropped() {
    let fixture = running().await;
    assert_open(&fixture).await;
    fixture.hypervisor.os.lock().unwrap().query_helper_garbles = true;
    assert_listing(&fixture.runtime.list_conversations(&[]).await.unwrap());
    assert_eq!(counts(&fixture), (1, 2, 0, 1));
    let os = &fixture.hypervisor.os;
    wait_until(|| os.lock().unwrap().query_helpers_ended == 1).await;
    assert!(os.lock().unwrap().signals.contains(&"KILL".to_owned()));

    os.lock().unwrap().query_helper_garbles = false;
    tokio::time::pause();
    assert_open(&fixture).await;
    assert_eq!(
        counts(&fixture),
        (1, 2, 1, 1),
        "no new helper within the minute"
    );
    tokio::time::advance(PAST_REST).await;
    assert_open(&fixture).await;
    assert_eq!(counts(&fixture), (2, 3, 1, 1));
}

#[tokio::test]
async fn a_helper_that_hangs_is_killed_at_the_timeout_and_its_question_asked_again() {
    let fixture = running().await;
    assert_open(&fixture).await;
    fixture.hypervisor.os.lock().unwrap().query_helper_hangs = true;
    tokio::time::pause();
    let started = tokio::time::Instant::now();
    assert_open(&fixture).await;
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(2) && waited < Duration::from_secs(5),
        "the helper gets 2 s of the open check's 5, the one-shot command the rest: {waited:?}"
    );
    assert_eq!(counts(&fixture), (1, 2, 1, 0));
    let os = &fixture.hypervisor.os;
    wait_until(|| os.lock().unwrap().query_helpers_ended == 1).await;
    assert!(os.lock().unwrap().signals.contains(&"KILL".to_owned()));

    os.lock().unwrap().query_helper_hangs = false;
    assert_open(&fixture).await;
    assert_eq!(
        counts(&fixture),
        (1, 2, 2, 0),
        "no new helper within the minute"
    );
    tokio::time::advance(PAST_REST).await;
    assert_open(&fixture).await;
    assert_eq!(counts(&fixture), (2, 3, 2, 0));
}

#[tokio::test]
async fn the_open_check_fails_alike_with_and_without_the_helper() {
    let fixture = running().await;
    fixture
        .hypervisor
        .os
        .lock()
        .unwrap()
        .open_conversations_unreadable = true;
    let answered = fixture.runtime.open_conversations().await.unwrap_err();
    assert!(matches!(answered, InstanceError::GuestCommand { .. }));
    assert_eq!(counts(&fixture), (1, 1, 0, 0));
    assert!(
        fixture.runtime.open_conversations().await.is_err(),
        "a failed question is no broken helper"
    );
    assert_eq!(counts(&fixture), (1, 2, 0, 0));

    fixture.hypervisor.os.lock().unwrap().query_helper_garbles = true;
    let one_shot = fixture.runtime.open_conversations().await.unwrap_err();
    assert_eq!(counts(&fixture).2, 1);
    assert_eq!(one_shot.to_string(), answered.to_string());
}

#[tokio::test]
async fn the_helper_never_keeps_linux_from_idling() {
    // Before the minute can begin: how much of it is gone once the clock stops is the machine's
    // to say.
    let started = tokio::time::Instant::now();
    let fixture = running_with(|spec| spec.idle_minutes = 1).await;
    assert_open(&fixture).await;
    assert_eq!(fixture.hypervisor.os.lock().unwrap().query_helpers, 1);
    tokio::time::pause();
    fixture
        .wait_for_within(Duration::from_secs(600), |state| {
            *state == InstanceState::Stopped(StopCause::Idle)
        })
        .await;
    assert!(started.elapsed() >= Duration::from_secs(60));
    assert!(matches!(
        fixture.runtime.open_conversations().await,
        Err(InstanceError::NotRunning)
    ));
}

#[tokio::test]
async fn each_boot_gets_its_own_helper() {
    let fixture = running().await;
    assert_open(&fixture).await;
    fixture
        .runtime
        .stop(cm_instance::StopMode::Graceful)
        .await
        .unwrap();
    fixture.runtime.ensure_ready().await.unwrap();
    assert_open(&fixture).await;
    assert_eq!(counts(&fixture), (2, 2, 0, 0));
}

#[tokio::test]
async fn temporary_files_are_cleared_as_root_in_a_running_linux_without_counting_as_activity() {
    let (sessions, quiet) = ([SESSION.to_owned()], Duration::from_secs(3600));
    let stopped = Fixture::new();
    let refused = stopped.runtime.clear_scratch(&sessions, quiet).await;
    assert!(matches!(refused, Err(InstanceError::NotRunning)));
    assert_eq!(stopped.hypervisor.launches(), 0, "it starts no Linux");

    let fixture = running().await;
    let os = &fixture.hypervisor.os;
    let answer = |text: String| os.lock().unwrap().scratch_answer = Some(text);
    answer(format!(
        r#"{{"cleared":{{"{SESSION}":4096}},"kept":{{"other":"used"}}}}"#
    ));
    let cleared = fixture
        .runtime
        .clear_scratch(&sessions, quiet)
        .await
        .unwrap();
    assert_eq!(
        cleared,
        ClearedScratch {
            cleared: BTreeMap::from([(SESSION.to_owned(), 4096)]),
            kept: BTreeMap::from([("other".to_owned(), "used".to_owned())]),
        }
    );
    assert!(fixture.runtime.activity().borrow().is_idle());
    let request: serde_json::Value =
        serde_json::from_str(&os.lock().unwrap().scratch_requests[0]).unwrap();
    let home = fixture.guest_home();
    let user = home.strip_prefix("/home/").unwrap();
    assert_eq!(
        request,
        serde_json::json!({ "user": user, "quiet": 3600, "sessions": [SESSION] })
    );

    answer("no answer at all".to_owned());
    let failed = fixture.runtime.clear_scratch(&sessions, quiet).await;
    assert!(matches!(failed, Err(InstanceError::GuestCommand { .. })));
}
