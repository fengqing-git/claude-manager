//! What is yet to ring does so before nobody is there to send it: the computer sleeps, phone
//! remote control is turned off or the daemon stops.

use pretty_assertions::assert_eq;
use tokio::sync::oneshot::{self, error::TryRecvError};

use super::*;
use crate::remote::power::PowerSignal;
use crate::remote::push::send::PushRefusal;

/// The computer is about to sleep; how long it was held awake for.
async fn sleeps(api: &Api) -> Duration {
    let (hold, released) = oneshot::channel::<()>();
    let started = Instant::now();
    let signal = PowerSignal::WillSleep(Box::new(hold));
    assert!(api.harness.power.signal(signal).await);
    assert!(released.await.is_err(), "it is only let go");
    started.elapsed()
}

/// A card rang on the activity, and its notification is to ring in most of a minute.
async fn rang() -> Api {
    let mut api = quick(Alerting::TAKEN).await;
    api.asks_to_run("pnpm test");
    api.passes(10).await;
    assert_eq!(api.rung(), [QUIET]);
    api
}

#[tokio::test(start_paused = true)]
async fn before_the_computer_sleeps() {
    let api = rang().await;
    api.harness
        .server
        .takes_pushes_in(Duration::from_millis(300));
    let held = sleeps(&api).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "it went before the sleep");
    assert!(held >= Duration::from_millis(300) && held < Duration::from_millis(400));
    assert!(api.harness.power.signal(PowerSignal::Woke).await);
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "once");

    // Nothing to say: it is held for its other last words only.
    let api = quick(Alerting::TAKEN).await;
    assert!(sleeps(&api).await < Duration::from_millis(100));

    // The system does not wait longer than a second, whatever the server does.
    let api = rang().await;
    api.harness.server.takes_pushes_in(Duration::from_secs(5));
    let held = sleeps(&api).await;
    assert!(held < cm_platform::power::SLEEP_GRACE, "{held:?}");
}

/// The one without a sound is on its way still as the other goes to ring, and the server takes
/// only the first: that is not taken for its word on the other.
#[tokio::test(start_paused = true)]
async fn while_the_one_without_a_sound_is_on_its_way() {
    let mut api = quick(Alerting::TAKEN).await;
    let server = Arc::clone(&api.harness.server);
    server.takes_pushes_in(Duration::from_millis(500));
    api.asks_to_run("pnpm test");
    api.rings_there().await;
    api.idle(Duration::from_millis(200)).await;
    assert_eq!(api.told().len(), 0, "it is on its way");
    let (hold, mut released) = oneshot::channel::<()>();
    let signal = PowerSignal::WillSleep(Box::new(hold));
    assert!(api.harness.power.signal(signal).await);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(api.rung(), [QUIET]);
    assert_eq!(released.try_recv(), Err(TryRecvError::Empty), "it is held");
    server.refuse_next_push(PushRefusal::Failed);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(released.try_recv(), Err(TryRecvError::Closed));
    assert!(api.harness.power.signal(PowerSignal::Woke).await);
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "it is tried again");
}

/// What the server did not take before the sleep rings once the computer is awake.
#[tokio::test(start_paused = true)]
async fn what_did_not_go_before_the_sleep_goes_after_it() {
    let api = rang().await;
    api.harness.server.refuse_next_push(PushRefusal::Failed);
    sleeps(&api).await;
    assert_eq!(api.rung(), [QUIET]);
    assert!(api.harness.power.signal(PowerSignal::Woke).await);
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD]);
}

/// While the server was asked, or as the need came while the computer went to sleep.
#[tokio::test(start_paused = true)]
async fn nothing_waits_for_the_server_as_the_computer_sleeps() {
    let mut api = quick(Alerting::Known {
        is_taken: true,
        after: Duration::from_secs(2),
    })
    .await;
    api.asks_to_run("pnpm test");
    api.passes(6).await;
    assert_eq!((api.alerts(), api.told().len()), (1, 0));
    sleeps(&api).await;
    assert_eq!(api.rung(), [ALOUD]);
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);
}

#[tokio::test(start_paused = true)]
async fn before_phone_remote_control_is_turned_off() {
    let api = rang().await;
    api.harness.remote.set_enabled(false, None).await.unwrap();
    tokio::time::sleep(TOLD).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "its minute is not over yet");
    // The activity ends, whatever it showed.
    let ended = api.last_summary();
    assert_eq!((ended.p, ended.y), (LivePhase::Off, None));
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "once");
}

#[tokio::test(start_paused = true)]
async fn before_the_daemon_stops() {
    let api = rang().await;
    api.harness
        .server
        .takes_pushes_in(Duration::from_millis(300));
    let started = Instant::now();
    api.harness.shutdown.cancel();
    api.harness.remote.stopped().await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "the daemon waits for it");
    assert!(started.elapsed() < Duration::from_secs(1));

    // Not for ever.
    let api = rang().await;
    api.harness.server.takes_pushes_in(Duration::from_secs(60));
    let started = Instant::now();
    api.harness.shutdown.cancel();
    api.harness.remote.stopped().await;
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_was_removed_hears_nothing_more() {
    let api = rang().await;
    let phone = api.id.to_string();
    api.harness.remote.remove_phone(phone, false).await.unwrap();
    tokio::time::sleep(LONG).await;
    assert_eq!(api.rung(), [QUIET]);
}
