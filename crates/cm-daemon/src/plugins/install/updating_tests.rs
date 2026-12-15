use cm_proto::{ErrorCode, PluginFailedUpdate, PluginState, PluginUpdateFailure, PluginVersion};
use jiff::Timestamp;
use serde_json::json;

use crate::plugins::install::ports::RunState;
use crate::plugins::install::release::Release;
use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG, TIMING, eventually};

async fn installed() -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness.install(Vec::new()).await.expect("installed");
    harness
}

fn releases(harness: &Harness) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(harness.plugins().join(ID))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "data")
        .collect();
    found.sort();
    found
}

fn current(harness: &Harness) -> (Release, Option<Release>, bool) {
    harness.installer.read(|state| {
        let record = state.record(ID).expect("installed");
        (record.current, record.previous, record.trial)
    })
}

fn release(text: &str) -> Release {
    let (version, build) = text.split_once('+').unwrap();
    Release::new(version, build.parse().unwrap()).unwrap()
}

fn failed_update(harness: &Harness) -> Option<PluginFailedUpdate> {
    harness.installer.view().plugins[0].failed_update.clone()
}

fn reason(harness: &Harness) -> Option<PluginUpdateFailure> {
    failed_update(harness).map(|failed| failed.reason)
}

fn now(harness: &Harness) -> Timestamp {
    *guard(&harness.clock)
}

#[tokio::test]
async fn updates_keep_the_release_before_and_drop_older_ones() {
    let harness = installed().await;
    std::fs::write(harness.data().join("kept.txt"), b"mine").unwrap();
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update(ID).await.expect("updated");
    assert_eq!(
        current(&harness),
        (release("1.3.0+1"), Some(release("1.2.0+1")), true)
    );
    assert_eq!(harness.runner.last_start().unwrap().version, "1.3.0");
    assert_eq!(releases(&harness), ["1.2.0+1", "1.3.0+1"]);

    eventually(|| !current(&harness).2).await;
    harness.store.publish(&Package::new("1.3.0", 2));
    harness.installer.update(ID).await.expect("a rebuild");
    assert_eq!(releases(&harness), ["1.3.0+1", "1.3.0+2"]);
    assert_eq!(
        std::fs::read(harness.data().join("kept.txt")).unwrap(),
        b"mine"
    );
    assert_eq!(
        guard(&harness.store.installed).last().unwrap(),
        &(SLUG.to_owned(), "1.3.0".to_owned())
    );

    harness
        .installer
        .update(ID)
        .await
        .expect("nothing newer is fine");
    assert_eq!(releases(&harness), ["1.3.0+1", "1.3.0+2"]);
}

#[tokio::test]
async fn versions_only_go_up() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.1.0", 9));
    harness
        .installer
        .update(ID)
        .await
        .expect("an older release is no update");
    assert_eq!(current(&harness).0, release("1.2.0+1"));
    assert!(harness.installer.check_updates().await.is_empty());
    assert_eq!(harness.installer.view().plugins[0].update, None);
}

#[tokio::test]
async fn a_new_release_that_does_not_start_gives_way_to_the_old_one() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    guard(&harness.runner.broken).insert("1.3.0".into());
    let error = harness
        .installer
        .update(ID)
        .await
        .expect_err("did not start");
    assert_eq!(error.code, ErrorCode::PluginStartFailed);
    assert_eq!(current(&harness), (release("1.2.0+1"), None, false));
    assert_eq!(harness.runner.last_start().unwrap().version, "1.2.0");
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    assert_eq!(releases(&harness), ["1.2.0+1"]);
    let failed = harness
        .installer
        .read(|state| state.record(ID).unwrap().failed_update.clone());
    assert_eq!(
        failed.map(|failed| failed.release),
        Some(release("1.3.0+1"))
    );
    let logs = harness.installer.logs(ID, None).unwrap();
    assert!(
        logs.iter()
            .any(|line| line.message.contains("1.2.0 (build 1) runs again")),
        "{logs:?}"
    );
}

#[tokio::test]
async fn a_new_release_that_keeps_failing_in_its_first_minute_goes_back() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    guard(&harness.runner.crashing).insert("1.3.0".into());
    harness
        .installer
        .update(ID)
        .await
        .expect("it said it started");
    eventually(|| current(&harness).0 == release("1.2.0+1")).await;
    assert_eq!(current(&harness), (release("1.2.0+1"), None, false));
    eventually(|| harness.runner.last_start().unwrap().version == "1.2.0").await;
    eventually(|| releases(&harness) == ["1.2.0+1"]).await;
    let failed = harness
        .installer
        .read(|state| state.record(ID).unwrap().failed_update.clone())
        .unwrap();
    assert_eq!(failed.release, release("1.3.0+1"));
    assert!(failed.reason.contains("3 times"), "{}", failed.reason);
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Crashed));

    // The release that would not run is not tried again by itself.
    harness.installer.update_all().await;
    assert_eq!(current(&harness).0, release("1.2.0+1"));
    assert_eq!(
        harness.installer.view().plugins[0].update,
        Some(PluginVersion {
            version: "1.3.0".into(),
            build: 1
        })
    );
}

#[tokio::test]
async fn a_release_that_runs_through_its_first_minute_stays() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update(ID).await.expect("updated");
    tokio::time::sleep(TIMING.trial * 2).await;
    assert_eq!(
        current(&harness),
        (release("1.3.0+1"), Some(release("1.2.0+1")), false)
    );
}

#[tokio::test]
async fn without_auto_update_newer_releases_are_only_shown() {
    let harness = installed().await;
    harness.installer.set_auto_update(false).await.unwrap();
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update_all().await;
    assert_eq!(current(&harness).0, release("1.2.0+1"));
    let view = harness.installer.view();
    assert!(!view.auto_update);
    assert_eq!(
        view.plugins[0].update,
        Some(PluginVersion {
            version: "1.3.0".into(),
            build: 1
        })
    );

    harness.installer.set_auto_update(true).await.unwrap();
    eventually(|| current(&harness).0 == release("1.3.0+1")).await;
    assert_eq!(harness.installer.view().plugins[0].update, None);
}

#[tokio::test]
async fn auto_update_takes_new_permissions_and_they_show() {
    let harness = installed().await;
    let mut package = Package::new("1.3.0", 1);
    package.document["permissions"] = json!(["chat.send", "accounts.read"]);
    package.manifest["permissions"] = json!([{"scope": "chat.send"}, {"scope": "accounts.read"}]);
    harness.store.publish(&package);
    harness.installer.update_all().await;
    assert_eq!(current(&harness).0, release("1.3.0+1"));
    let launch = harness.runner.last_start().unwrap();
    assert!(launch.permissions.contains(&"accounts.read".to_owned()));
}

#[tokio::test]
async fn notes_maintenance_and_leaves_disabled_plugins_stopped_through_updates() {
    let harness = installed().await;
    guard(&harness.store.maintenance).insert(SLUG.into());
    harness.installer.check_updates().await;
    assert!(harness.installer.view().plugins[0].maintenance);
    guard(&harness.store.maintenance).clear();
    harness.installer.check_updates().await;
    assert!(!harness.installer.view().plugins[0].maintenance);

    harness.installer.set_enabled(ID, false).await.unwrap();
    harness.store.publish(&Package::new("1.3.0", 1));
    harness
        .installer
        .update(ID)
        .await
        .expect("updated while off");
    assert_eq!(
        current(&harness),
        (release("1.3.0+1"), Some(release("1.2.0+1")), false)
    );
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    assert_eq!(
        harness.installer.view().plugins[0].state,
        PluginState::Stopped
    );
    harness.installer.set_enabled(ID, true).await.unwrap();
    assert_eq!(harness.runner.last_start().unwrap().version, "1.3.0");
}

#[tokio::test]
async fn why_an_update_failed_outlasts_a_restart_and_goes_once_one_is_installed() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    guard(&harness.runner.broken).insert("1.3.0".into());
    harness
        .installer
        .update(ID)
        .await
        .expect_err("did not start");
    let failed = failed_update(&harness).expect("kept");
    assert_eq!(
        failed,
        PluginFailedUpdate {
            version: "1.3.0".into(),
            build: 1,
            at: now(&harness),
            reason: PluginUpdateFailure::Start,
        }
    );
    let json = serde_json::to_value(harness.installer.view()).unwrap();
    assert_eq!(json["plugins"][0]["failedUpdate"]["reason"], "start");
    assert!(
        !json.to_string().contains("lifecycle.start failed"),
        "the installer's own words stay in the log"
    );

    let harness = harness.restart().await;
    assert_eq!(failed_update(&harness), Some(failed));
    harness.installer.update(ID).await.expect("updated");
    assert_eq!(current(&harness).0, release("1.3.0+1"));
    assert_eq!(failed_update(&harness), None);
    let kept = harness
        .installer
        .read(|state| state.record(ID).unwrap().failed_update.clone());
    assert_eq!(kept, None);
}

#[tokio::test]
async fn says_why_in_a_word_of_its_own_for_each_kind_of_failure() {
    let harness = installed().await;
    harness.installer.set_auto_update(false).await.unwrap();
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.check_updates().await;

    *guard(&harness.store.refusing) = Some(ErrorCode::StoreClosed);
    let error = harness.installer.update(ID).await.expect_err("closed");
    assert_eq!(error.code, ErrorCode::StoreClosed);
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Download));
    assert_eq!(failed_update(&harness).unwrap().version, "1.3.0");
    *guard(&harness.store.refusing) = None;

    *guard(&harness.store.swapped) = Some(b"not the signed zip".to_vec());
    harness.installer.update(ID).await.expect_err("differs");
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Package));
    *guard(&harness.store.swapped) = None;

    *guard(&harness.compiler.fails) = true;
    harness
        .installer
        .update(ID)
        .await
        .expect_err("not compiled");
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Prepare));
    *guard(&harness.compiler.fails) = false;

    let mut newer = Package::new("1.4.0", 1);
    newer.document["minApp"] = json!("9.0.0");
    harness.store.publish(&newer);
    harness
        .installer
        .update(ID)
        .await
        .expect_err("needs a newer app");
    let failed = failed_update(&harness).unwrap();
    assert_eq!(
        (failed.version.as_str(), failed.reason),
        ("1.4.0", PluginUpdateFailure::NeedsNewerApp)
    );
    assert_eq!(
        harness.installer.view().plugins[0].update,
        Some(PluginVersion {
            version: "1.4.0".into(),
            build: 1
        }),
        "the release that failed is the one on offer"
    );

    harness.store.publish(&Package::new("1.4.0", 2));
    harness
        .store
        .block(Some("1.4.0"), cm_proto::PluginBlockAction::Disable);
    harness.installer.update(ID).await.expect_err("blocked");
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Blocked));
    harness.store.unblock();

    // Stopping it on purpose is no failure, and leaves the one before as it was.
    *guard(&harness.store.hold) = Some(std::sync::Arc::new(tokio::sync::Notify::new()));
    let installer = std::sync::Arc::clone(&harness.installer);
    let update = tokio::spawn(async move { installer.update(ID).await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    harness.installer.cancel(SLUG);
    let stopped = update.await.unwrap().expect_err("cancelled");
    assert_eq!(stopped.code, ErrorCode::Cancelled);
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Blocked));
    assert_eq!(current(&harness).0, release("1.2.0+1"));
}

#[tokio::test]
async fn a_failed_download_is_tried_again_by_itself_and_a_newer_release_clears_a_failure() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.check_updates().await;
    *guard(&harness.store.refusing) = Some(ErrorCode::Unavailable);
    harness.installer.update(ID).await.expect_err("offline");
    assert_eq!(reason(&harness), Some(PluginUpdateFailure::Download));
    *guard(&harness.store.refusing) = None;
    harness.installer.update_all().await;
    assert_eq!(current(&harness).0, release("1.3.0+1"));
    assert_eq!(failed_update(&harness), None);

    eventually(|| !current(&harness).2).await;
    harness.installer.set_auto_update(false).await.unwrap();
    harness.store.publish(&Package::new("1.4.0", 1));
    guard(&harness.runner.broken).insert("1.4.0".into());
    harness
        .installer
        .update(ID)
        .await
        .expect_err("did not start");
    harness.installer.check_updates().await;
    assert_eq!(
        reason(&harness),
        Some(PluginUpdateFailure::Start),
        "still the newest"
    );
    harness.store.publish(&Package::new("1.4.0", 2));
    harness.installer.check_updates().await;
    assert_eq!(failed_update(&harness), None);
    assert_eq!(
        harness.installer.view().plugins[0].update,
        Some(PluginVersion {
            version: "1.4.0".into(),
            build: 2
        })
    );
}

#[tokio::test]
async fn the_last_check_moves_only_when_the_store_answers_about_every_plugin() {
    let harness = installed().await;
    assert_eq!(harness.installer.view().checked_at, None);
    harness.installer.check_updates().await;
    let first = now(&harness);
    assert_eq!(harness.installer.view().checked_at, Some(first));

    harness.pass_days(1);
    *guard(&harness.store.refusing) = Some(ErrorCode::StoreClosed);
    harness.installer.check_updates().await;
    assert_eq!(harness.installer.view().checked_at, Some(first));
    *guard(&harness.store.refusing) = None;

    // The store saying its publisher is working on it is an answer too.
    guard(&harness.store.maintenance).insert(SLUG.into());
    harness.installer.check_updates().await;
    let second = now(&harness);
    assert!(second > first);
    assert_eq!(harness.installer.view().checked_at, Some(second));

    let harness = harness.restart().await;
    assert_eq!(harness.installer.view().checked_at, Some(second));
}
