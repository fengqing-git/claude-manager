use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_proto::{ErrorCode, PluginBlockAction, PluginGrantEnd, PluginState};
use tokio::sync::{Notify, watch};

use super::{Member, SignedIn, Turn};
use crate::plugins::install::ports::RunState;
use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package, eventually};

fn named(who: &str) -> SignedIn {
    Some(Some(who.to_owned()))
}

async fn installed() -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness.install(Vec::new()).await.expect("installed");
    std::fs::write(harness.data().join("notes.txt"), b"mine").unwrap();
    harness
}

fn starts(harness: &Harness) -> usize {
    guard(&harness.runner.starts).len()
}

#[test]
fn signing_out_and_someone_else_signing_in_turn_the_plugins() {
    let mut member = Member::new(&None);
    assert_eq!(member.turn(None), Turn::Nothing);
    assert_eq!(member.turn(Some(None)), Turn::Start);
    // The server names whoever signed in; the status changing otherwise, as when the server is
    // out of reach, leaves the same person signed in.
    assert_eq!(member.turn(named("ada")), Turn::Nothing);
    assert_eq!(member.turn(named("ada")), Turn::Nothing);
    assert_eq!(member.turn(Some(None)), Turn::Nothing);
    assert_eq!(member.turn(named("bob")), Turn::Restart);
    assert_eq!(member.turn(None), Turn::Stop);
    assert_eq!(member.turn(None), Turn::Nothing);
    assert_eq!(member.turn(named("bob")), Turn::Start);

    let mut member = Member::new(&named("ada"));
    assert_eq!(member.turn(named("ada")), Turn::Nothing);
    assert_eq!(member.turn(None), Turn::Stop);
}

#[tokio::test]
async fn signing_out_stops_every_plugin_and_signing_in_starts_it_again() {
    let harness = installed().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    let before = starts(&harness);

    harness.installer.sign_out().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    let plugin = &harness.installer.view().plugins[0];
    assert!(plugin.enabled, "its switch stays on");
    assert_eq!(plugin.state, PluginState::Stopped);
    assert_eq!(
        std::fs::read(harness.data().join("notes.txt")).unwrap(),
        b"mine"
    );
    // Turned off and on, or let go by the blocklist, meanwhile: it still waits.
    harness.installer.set_enabled(ID, false).await.unwrap();
    harness.installer.set_enabled(ID, true).await.unwrap();
    harness.installer.apply_blocklist().await;
    assert_eq!(starts(&harness), before);
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));

    harness.installer.sign_in().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    assert_eq!(starts(&harness), before + 1);
    harness.installer.sign_in().await;
    assert_eq!(starts(&harness), before + 1, "started once");
}

/// Whoever was let in to this computer does not stay for as long as the change takes.
#[tokio::test]
async fn signing_out_ends_sessions_before_a_change_under_way_is_done() {
    let harness = installed().await;
    harness.installer.set_enabled(ID, false).await.unwrap();
    let before = starts(&harness);
    guard(&harness.runner.stops).clear();
    let hold = Arc::new(Notify::new());
    *guard(&harness.runner.hold) = Some(Arc::clone(&hold));
    let installer = Arc::clone(&harness.installer);
    let change = tokio::spawn(async move { installer.set_enabled(ID, true).await });
    eventually(|| starts(&harness) > before).await;

    harness.installer.sign_out().await;
    assert_eq!(*guard(&harness.runner.stops), [None]);
    hold.notify_one();
    change.await.unwrap().expect("turned on");
    eventually(|| guard(&harness.runner.stops).len() == 2).await;
    let last = guard(&harness.runner.stops)[1];
    assert_eq!(last, Some(PluginGrantEnd::SignedOut));
}

#[tokio::test]
async fn a_plugin_turned_off_stays_off_after_signing_in() {
    let harness = installed().await;
    harness.installer.set_enabled(ID, false).await.unwrap();
    let before = starts(&harness);
    harness.installer.sign_out().await;
    harness.installer.sign_in().await;
    assert_eq!(starts(&harness), before);
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    assert!(!harness.installer.view().plugins[0].enabled);
}

#[tokio::test]
async fn starting_signed_out_runs_nothing_until_someone_signs_in() {
    let harness = installed().await.restart_signed_out().await;
    assert!(harness.runner.last_start().is_none(), "nothing ran");
    let plugin = &harness.installer.view().plugins[0];
    assert!(plugin.enabled);
    assert_eq!(plugin.state, PluginState::Stopped);

    harness.installer.sign_in().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
}

#[tokio::test]
async fn each_sign_in_asks_the_store_about_a_plugin_once() {
    let harness = installed().await;
    let asked = || *guard(&harness.store.asked);
    let before = asked();
    harness.installer.sign_out().await;
    harness.installer.sign_in().await;
    eventually(|| asked() > before).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(asked(), before + 1);
}

/// The store is closed to someone new on this computer until the server has said it is open.
#[tokio::test]
async fn signing_in_checks_for_updates_once_the_store_has_opened() {
    let harness = installed().await.restart_signed_out().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    let opening = Arc::new(Notify::new());
    *guard(&harness.store.opening) = Some(Arc::clone(&opening));
    *guard(&harness.store.refusing) = Some(ErrorCode::StoreClosed);
    let before = *guard(&harness.store.asked);
    harness.installer.sign_in().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(*guard(&harness.store.asked), before, "it would be refused");

    *guard(&harness.store.refusing) = None;
    opening.notify_one();
    let version = || harness.runner.last_start().map(|launch| launch.version);
    eventually(|| version().as_deref() == Some("1.3.0")).await;
}

#[tokio::test]
async fn the_blocklist_applies_while_nobody_is_signed_in() {
    let harness = installed().await.restart_signed_out().await;
    harness.store.block(None, PluginBlockAction::Uninstall);
    harness.installer.apply_blocklist().await;
    assert!(
        !harness.plugins().join(ID).exists(),
        "removed with its data"
    );
    harness.installer.sign_in().await;
    assert!(harness.runner.last_start().is_none());
}

#[tokio::test]
async fn follows_who_is_signed_in_not_whether_the_server_answers() {
    let harness = installed().await;
    let (ticks, changes) = watch::channel(0_u64);
    let who = Arc::new(Mutex::new(named("ada")));
    let now = Arc::clone(&who);
    let follower = tokio::spawn(Arc::clone(&harness.installer).follow_members(
        changes,
        Member::new(&named("ada")),
        move || guard(&now).clone(),
    ));
    let tick = || ticks.send_modify(|tick| *tick += 1);
    let before = starts(&harness);

    // Out of reach, the status changes and the same person stays signed in.
    tick();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    assert_eq!(starts(&harness), before);

    // Someone else signs in: it starts again, for them.
    *guard(&who) = named("bob");
    tick();
    eventually(|| starts(&harness) == before + 1).await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));

    *guard(&who) = None;
    tick();
    eventually(|| harness.runner.state(ID) == Some(RunState::Stopped)).await;
    assert!(harness.installer.view().plugins[0].enabled);

    *guard(&who) = named("bob");
    tick();
    eventually(|| harness.runner.state(ID) == Some(RunState::Running)).await;
    assert_eq!(starts(&harness), before + 2);
    follower.abort();
}
