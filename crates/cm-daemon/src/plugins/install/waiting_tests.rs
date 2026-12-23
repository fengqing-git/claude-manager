//! Updates that wait: an automatic one for the session its plugin hosts, and one asked for while
//! another of the same plugin is under way.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ErrorCode, Event};
use tokio::sync::{Notify, broadcast};
use tokio_util::sync::CancellationToken;

use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG, eventually};

const WAITS: &str = "the update waits for the session it hosts to end";

async fn installed() -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness.install(Vec::new()).await.expect("installed");
    harness
}

/// The version it was started with last.
fn running(harness: &Harness) -> String {
    harness.runner.last_start().expect("started").version
}

fn starts_of(harness: &Harness, version: &str) -> usize {
    guard(&harness.runner.starts)
        .iter()
        .filter(|launch| launch.version == version)
        .count()
}

/// How often its log says `words`.
fn said(harness: &Harness, words: &str) -> usize {
    let lines = harness.installer.logs(ID, None).unwrap();
    lines.iter().filter(|line| line.message == words).count()
}

/// Installs what waited once sessions end, until what it answers is cancelled.
async fn following_sessions(harness: &Harness) -> CancellationToken {
    let stopping = CancellationToken::new();
    tokio::spawn(Arc::clone(&harness.installer).follow_sessions(stopping.clone()));
    tokio::task::yield_now().await;
    stopping
}

/// 1.3.0 in the store, waiting for the session the plugin hosts.
async fn one_waits(harness: &Harness) {
    harness.runner.set_session(ID, true);
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update_all().await;
    assert!(guard(&harness.installer.held).contains(ID));
}

/// Long enough for an update let through to have been tried.
async fn a_while() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn an_automatic_update_waits_for_the_session_its_plugin_hosts_to_end() {
    let harness = installed().await;
    following_sessions(&harness).await;
    harness.runner.set_session(ID, true);
    harness.store.publish(&Package::new("1.3.0", 1));

    harness.installer.update_all().await;
    assert_eq!(running(&harness), "1.2.0");
    let shown = harness.installer.view().plugins[0].clone();
    assert_eq!(
        shown.update.map(|update| update.version).as_deref(),
        Some("1.3.0")
    );
    assert!(shown.failed_update.is_none(), "waiting is no failure");
    harness.installer.update_all().await;
    assert_eq!(said(&harness, WAITS), 1, "said once");

    harness.runner.set_session(ID, false);
    eventually(|| running(&harness) == "1.3.0").await;
    assert!(guard(&harness.installer.held).is_empty());
}

#[tokio::test]
async fn a_session_that_begins_while_it_downloads_holds_it_back_too() {
    let harness = installed().await;
    let hold = Arc::new(Notify::new());
    *guard(&harness.store.hold) = Some(Arc::clone(&hold));
    harness.store.publish(&Package::new("1.3.0", 1));
    let installer = Arc::clone(&harness.installer);
    let updating = tokio::spawn(async move { installer.update_all().await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    harness.runner.set_session(ID, true);
    *guard(&harness.store.hold) = None;
    hold.notify_one();
    updating.await.unwrap();
    assert_eq!(running(&harness), "1.2.0");
    assert_eq!(said(&harness, WAITS), 1);
    assert!(!harness.plugins().join(ID).join("1.3.0+1").exists());

    following_sessions(&harness).await;
    harness.runner.set_session(ID, false);
    eventually(|| running(&harness) == "1.3.0").await;
}

/// Whether the plugin is being updated, as the app's windows were told last since `events` was
/// read before.
fn told_updating(events: &mut broadcast::Receiver<Event>) -> Option<bool> {
    let mut told = None;
    while let Ok(event) = events.try_recv() {
        if let Event::PluginsChanged(list) = event {
            told = Some(list.plugins[0].updating);
        }
    }
    told
}

#[tokio::test]
async fn the_app_hears_when_an_update_begins_and_that_it_is_over_however_it_ends() {
    let harness = installed().await;
    let mut events = harness.events.subscribe();
    let (_hold, stopped) = two_updates(&harness).await;
    eventually(|| told_updating(&mut events) == Some(true)).await;
    harness.installer.cancel(SLUG);
    stopped.await.unwrap();
    assert_eq!(told_updating(&mut events), Some(false), "stopped");

    let (hold, waits) = two_updates(&harness).await;
    eventually(|| told_updating(&mut events) == Some(true)).await;
    harness.runner.set_session(ID, true);
    *guard(&harness.store.hold) = None;
    hold.notify_one();
    waits.await.unwrap();
    assert!(guard(&harness.installer.held).contains(ID));
    assert_eq!(
        told_updating(&mut events),
        Some(false),
        "waits for the session"
    );

    harness.runner.set_session(ID, false);
    harness.installer.update_all().await;
    assert_eq!(running(&harness), "1.3.0");
    assert_eq!(told_updating(&mut events), Some(false), "installed");
}

#[tokio::test]
async fn one_that_waits_is_left_alone_once_auto_update_is_off() {
    let harness = installed().await;
    following_sessions(&harness).await;
    harness.runner.set_session(ID, true);
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update_all().await;
    harness.installer.set_auto_update(false).await.unwrap();

    harness.runner.set_session(ID, false);
    eventually(|| guard(&harness.installer.held).is_empty()).await;
    assert_eq!(running(&harness), "1.2.0");
}

#[tokio::test]
async fn one_whose_session_ends_as_it_is_held_goes_on_at_once() {
    let harness = installed().await;
    harness.runner.set_session(ID, true);
    guard(&harness.runner.ending).insert(ID.into());
    harness.store.publish(&Package::new("1.3.0", 1));
    // Nobody follows sessions here: the end was told before the update was held.
    harness.installer.update_all().await;
    assert_eq!(running(&harness), "1.3.0");
    assert!(guard(&harness.installer.held).is_empty());
    assert_eq!(said(&harness, WAITS), 0);
}

#[tokio::test]
async fn one_that_waits_as_its_person_signs_out_goes_on_at_the_next_sign_in() {
    let harness = installed().await;
    following_sessions(&harness).await;
    one_waits(&harness).await;

    *guard(&harness.store.refusing) = Some(ErrorCode::AuthRequired);
    harness.installer.sign_out().await;
    a_while().await;
    let shown = harness.installer.view().plugins[0].clone();
    assert!(shown.failed_update.is_none(), "nothing failed");
    assert_eq!(shown.version, "1.2.0");

    *guard(&harness.store.refusing) = None;
    harness.installer.sign_in().await;
    eventually(|| running(&harness) == "1.3.0").await;
    eventually(|| guard(&harness.installer.held).is_empty()).await;
}

#[tokio::test]
async fn being_signed_out_is_no_failure_of_an_update() {
    let harness = installed().await;
    harness.installer.set_auto_update(false).await.unwrap();
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.check_updates().await;
    *guard(&harness.store.refusing) = Some(ErrorCode::AuthRequired);
    let error = harness.installer.update(ID).await.expect_err("signed out");
    assert_eq!(error.code, ErrorCode::AuthRequired);
    let shown = harness.installer.view().plugins[0].clone();
    assert!(shown.failed_update.is_none());
    assert_eq!(
        shown.update.map(|update| update.version).as_deref(),
        Some("1.3.0")
    );
}

#[tokio::test]
async fn one_that_waits_as_the_daemon_stops_is_left_for_the_next_start() {
    let harness = installed().await;
    let stopping = following_sessions(&harness).await;
    one_waits(&harness).await;

    stopping.cancel();
    harness.runner.set_session(ID, false);
    a_while().await;
    assert_eq!(running(&harness), "1.2.0");
    assert_eq!(starts_of(&harness, "1.3.0"), 0);

    let harness = harness.restart().await;
    harness.installer.update_all().await;
    assert_eq!(running(&harness), "1.3.0");
}

#[tokio::test]
async fn updating_by_hand_ends_the_session_at_once() {
    let harness = installed().await;
    harness.runner.set_session(ID, true);
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update(ID).await.expect("updated");
    assert_eq!(running(&harness), "1.3.0");
    assert!(guard(&harness.runner.sessions).is_empty());
    assert_eq!(said(&harness, WAITS), 0);
}

/// The update a check starts by itself, held in its download, and the person's after it.
async fn two_updates(harness: &Harness) -> (Arc<Notify>, tokio::task::JoinHandle<()>) {
    let hold = Arc::new(Notify::new());
    *guard(&harness.store.hold) = Some(Arc::clone(&hold));
    harness.store.publish(&Package::new("1.3.0", 1));
    let installer = Arc::clone(&harness.installer);
    let first = tokio::spawn(async move { installer.update_all().await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    (hold, first)
}

#[tokio::test]
async fn updating_while_an_update_is_under_way_follows_it() {
    let harness = installed().await;
    let (hold, first) = two_updates(&harness).await;
    let installer = Arc::clone(&harness.installer);
    let asked = tokio::spawn(async move { installer.update(ID).await });
    tokio::task::yield_now().await;
    assert!(!asked.is_finished(), "no longer refused as busy");

    *guard(&harness.store.hold) = None;
    hold.notify_one();
    first.await.unwrap();
    asked.await.unwrap().expect("done along with it");
    assert_eq!(running(&harness), "1.3.0");
    assert_eq!(starts_of(&harness, "1.3.0"), 1);
}

#[tokio::test]
async fn stopping_the_update_under_way_stops_the_one_that_follows_it() {
    let harness = installed().await;
    let (_hold, first) = two_updates(&harness).await;
    let installer = Arc::clone(&harness.installer);
    let asked = tokio::spawn(async move { installer.update(ID).await });
    tokio::task::yield_now().await;

    harness.installer.cancel(SLUG);
    first.await.unwrap();
    let error = asked.await.unwrap().expect_err("stopped too");
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert_eq!(running(&harness), "1.2.0");
    assert!(!harness.installer.is_working(SLUG));
}
