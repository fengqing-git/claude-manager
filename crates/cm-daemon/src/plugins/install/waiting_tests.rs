//! Updates that wait: an automatic one for the session its plugin hosts, and one asked for while
//! another of the same plugin is under way.

use std::sync::Arc;

use cm_proto::ErrorCode;
use tokio::sync::Notify;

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

/// Installs what waited once sessions end.
async fn following_sessions(harness: &Harness) {
    tokio::spawn(Arc::clone(&harness.installer).follow_sessions());
    tokio::task::yield_now().await;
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
