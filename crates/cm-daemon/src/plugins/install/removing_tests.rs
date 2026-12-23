use cm_model::InstanceId;
use cm_proto::{ErrorCode, PluginBlockAction, PluginGrantEnd, PluginState};

use crate::plugins::install::ports::RunState;
use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG, eventually};

async fn installed() -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness.install(Vec::new()).await.expect("installed");
    std::fs::write(harness.data().join("notes.txt"), b"mine").unwrap();
    harness
}

#[tokio::test]
async fn removing_keeps_the_data_seven_days_to_restore() {
    let harness = installed().await;
    harness.installer.uninstall(ID).await.expect("removed");
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    assert_eq!(
        Harness::tree(&harness.plugins().join(ID)),
        ["data/", "data/notes.txt"]
    );
    assert_eq!(*guard(&harness.store.removed), [SLUG.to_owned()]);
    let view = harness.installer.view();
    assert!(view.plugins.is_empty());
    let removed = &view.removed[0];
    assert_eq!(
        (removed.id.as_str(), removed.version.as_str()),
        (ID, "1.2.0")
    );
    assert_eq!(
        removed
            .restorable_until
            .duration_since(removed.removed_at)
            .as_hours(),
        24 * 7
    );
    let error = harness.installer.uninstall(ID).await.expect_err("gone");
    assert_eq!(error.code, ErrorCode::NotFound);

    harness.store.publish(&Package::new("1.3.0", 1));
    harness
        .installer
        .restore(ID, |_| true)
        .await
        .expect("restored");
    let view = harness.installer.view();
    assert!(view.removed.is_empty());
    assert_eq!(view.plugins[0].version, "1.3.0");
    assert_eq!(
        std::fs::read(harness.data().join("notes.txt")).unwrap(),
        b"mine"
    );
    assert_eq!(harness.runner.last_start().unwrap().version, "1.3.0");
}

/// A session it was granted ends for the same reason (`plugins::grants`).
#[tokio::test]
async fn whatever_stops_a_plugin_says_why() {
    let harness = installed().await;
    // Only the person updates it here: signing in checks for updates too.
    harness.installer.set_auto_update(false).await.unwrap();
    let stops = || std::mem::take(&mut *guard(&harness.runner.stops));
    harness.installer.set_enabled(ID, false).await.unwrap();
    assert_eq!(stops(), [Some(PluginGrantEnd::PluginDisabled)]);
    harness.installer.set_enabled(ID, true).await.unwrap();

    harness.installer.sign_out().await;
    assert_eq!(stops(), [None, Some(PluginGrantEnd::SignedOut)]);
    harness.installer.sign_in().await;

    harness.store.block(None, PluginBlockAction::Disable);
    harness.installer.apply_blocklist().await;
    assert_eq!(stops(), [Some(PluginGrantEnd::PluginBlocked)]);
    harness.store.unblock();
    harness.installer.apply_blocklist().await;

    harness.store.publish(&Package::new("1.3.0", 1));
    guard(&harness.runner.broken).insert("1.3.0".into());
    let error = harness.installer.update(ID).await.expect_err("broken");
    assert_eq!(error.code, ErrorCode::PluginStartFailed);
    assert_eq!(stops(), [Some(PluginGrantEnd::PluginUpdated)]);

    harness.installer.uninstall(ID).await.expect("removed");
    assert_eq!(stops(), [Some(PluginGrantEnd::PluginRemoved)]);
}

#[tokio::test]
async fn data_goes_after_seven_days() {
    let harness = installed().await;
    harness.installer.uninstall(ID).await.expect("removed");
    harness.pass_days(6);
    harness.installer.purge_expired().await;
    assert!(harness.data().join("notes.txt").exists());
    assert!(
        guard(&harness.sandboxes.deleted).is_empty(),
        "kept to restore it"
    );
    harness.pass_days(1);
    harness.installer.purge_expired().await;
    assert!(!harness.plugins().join(ID).exists());
    assert!(harness.installer.view().removed.is_empty());
    assert_eq!(*guard(&harness.sandboxes.deleted), [SLUG.to_owned()]);
    harness.installer.purge_expired().await;
    assert_eq!(guard(&harness.sandboxes.deleted).len(), 1, "once");
    let error = harness
        .installer
        .restore(ID, |_| true)
        .await
        .expect_err("too late");
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn restoring_brings_back_the_accounts_that_still_exist() {
    let harness = Harness::new().await;
    harness
        .store
        .publish(&Package::new("1.2.0", 1).account_level());
    let (kept, deleted) = (InstanceId::generate(), InstanceId::generate());
    harness
        .install(vec![kept, deleted])
        .await
        .expect("installed");
    harness.installer.uninstall(ID).await.expect("removed");
    harness
        .installer
        .restore(ID, |account| account == kept)
        .await
        .expect("restored");
    assert_eq!(harness.installer.view().plugins[0].accounts, [kept]);
    assert_eq!(harness.runner.last_start().unwrap().accounts, [kept]);
}

#[tokio::test]
async fn the_blocklist_stops_a_plugin_until_it_lets_go() {
    let harness = installed().await;
    harness
        .store
        .block(Some("1.2.0"), PluginBlockAction::Disable);
    harness.installer.apply_blocklist().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    let plugin = &harness.installer.view().plugins[0];
    assert_eq!(plugin.state, PluginState::Stopped);
    assert_eq!(
        plugin.blocked.as_ref().map(|block| block.action),
        Some(PluginBlockAction::Disable)
    );
    assert!(plugin.enabled, "the person's switch is theirs");
    let error = harness.installer.set_enabled(ID, true).await;
    assert!(error.is_ok(), "already on");
    harness.installer.set_enabled(ID, false).await.unwrap();
    let error = harness
        .installer
        .set_enabled(ID, true)
        .await
        .expect_err("blocked");
    assert_eq!(error.code, ErrorCode::PluginBlocked);
    harness.installer.set_enabled(ID, false).await.unwrap();

    harness.store.unblock();
    harness.installer.apply_blocklist().await;
    assert_eq!(
        harness.runner.state(ID),
        Some(RunState::Stopped),
        "it stays off as the person set"
    );
    harness
        .installer
        .set_enabled(ID, true)
        .await
        .expect("allowed again");
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));

    harness.store.block(None, PluginBlockAction::Disable);
    harness.installer.apply_blocklist().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    harness.store.unblock();
    harness.installer.apply_blocklist().await;
    assert_eq!(
        harness.runner.state(ID),
        Some(RunState::Running),
        "started again"
    );
    assert!(harness.data().join("notes.txt").exists());
}

#[tokio::test]
async fn the_blocklist_can_remove_a_plugin_with_its_data() {
    let harness = installed().await;
    let follower = tokio::spawn(std::sync::Arc::clone(&harness.installer).follow_blocklist());
    harness.store.block(None, PluginBlockAction::Uninstall);
    // Telling the store is the last of it.
    eventually(|| !guard(&harness.store.removed).is_empty()).await;
    assert!(!harness.plugins().join(ID).exists());
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    let plugin = &harness.installer.view().plugins[0];
    assert_eq!(
        plugin.blocked.as_ref().map(|block| block.action),
        Some(PluginBlockAction::Uninstall)
    );
    assert_eq!(plugin.state, PluginState::Stopped);
    assert_eq!(*guard(&harness.store.removed), [SLUG.to_owned()]);
    assert_eq!(*guard(&harness.sandboxes.deleted), [SLUG.to_owned()]);
    let error = harness.installer.update(ID).await.expect_err("removed");
    assert_eq!(error.code, ErrorCode::PluginBlocked);

    harness.store.unblock();
    eventually(|| harness.installer.view().plugins.is_empty()).await;
    follower.abort();
    harness.install(Vec::new()).await.expect("installed anew");
    assert!(!harness.data().join("notes.txt").exists());
}

#[tokio::test]
async fn the_blocklist_removes_kept_data_of_removed_plugins() {
    let harness = installed().await;
    harness.installer.uninstall(ID).await.unwrap();
    harness.store.block(None, PluginBlockAction::Uninstall);
    harness.installer.apply_blocklist().await;
    assert!(!harness.plugins().join(ID).exists());
    assert!(harness.installer.view().removed.is_empty());
    assert_eq!(*guard(&harness.sandboxes.deleted), [SLUG.to_owned()]);
}

#[tokio::test]
async fn account_plugins_let_go_of_deleted_accounts() {
    let harness = Harness::new().await;
    harness
        .store
        .publish(&Package::new("1.2.0", 1).account_level());
    let (one, two) = (InstanceId::generate(), InstanceId::generate());
    harness.install(vec![one]).await.expect("installed");
    harness
        .installer
        .set_accounts(ID, vec![one, two])
        .await
        .expect("attached");
    assert_eq!(harness.runner.last_start().unwrap().accounts, [one, two]);
    harness.installer.account_removed(one).await;
    assert_eq!(harness.installer.view().plugins[0].accounts, [two]);
    assert_eq!(harness.runner.last_start().unwrap().accounts, [two]);
    harness.installer.forget_missing_accounts(|_| false).await;
    assert!(harness.installer.view().plugins[0].accounts.is_empty());
}

#[tokio::test]
async fn logs_hold_the_plugins_lines_and_the_installers_notes() {
    let harness = installed().await;
    let logs = harness.installer.logs(ID, Some(50)).unwrap();
    assert!(
        logs.iter()
            .any(|line| line.message == "hello from the plugin")
    );
    assert!(logs.iter().any(|line| line.message.contains("installed")));
    assert!(logs.windows(2).all(|pair| pair[0].at <= pair[1].at));
    assert_eq!(harness.installer.logs(ID, Some(1)).unwrap().len(), 1);
    let error = harness
        .installer
        .logs("0e9d8c7b-6a5f-4e3d-9c2b-1a0f9e8d7c6b", None)
        .expect_err("unknown");
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn the_blocklist_kept_here_applies_whoever_is_signed_in() {
    for refusal in [
        ErrorCode::AuthRequired,
        ErrorCode::UserBanned,
        ErrorCode::StoreClosed,
    ] {
        let harness = installed().await;
        let follower = tokio::spawn(std::sync::Arc::clone(&harness.installer).follow_blocklist());
        *guard(&harness.store.refusing) = Some(refusal);
        assert!(
            harness.installer.check_updates().await.is_empty(),
            "{refusal:?}: no store"
        );
        harness.store.block(None, PluginBlockAction::Disable);
        eventually(|| harness.runner.state(ID) == Some(RunState::Stopped)).await;
        let error = harness.installer.set_enabled(ID, false).await;
        assert!(error.is_ok());
        let error = harness
            .installer
            .set_enabled(ID, true)
            .await
            .expect_err("blocked");
        assert_eq!(error.code, ErrorCode::PluginBlocked, "{refusal:?}");

        harness.store.block(None, PluginBlockAction::Uninstall);
        eventually(|| !harness.plugins().join(ID).exists()).await;
        let plugin = &harness.installer.view().plugins[0];
        assert_eq!(
            plugin.blocked.as_ref().map(|block| block.action),
            Some(PluginBlockAction::Uninstall)
        );
        follower.abort();
    }
}

#[tokio::test]
async fn at_a_start_the_kept_blocklist_decides_before_anything_starts() {
    // Blocks adopted while the daemon was not running, and no newer list can be fetched now.
    let harness = installed().await;
    harness
        .store
        .block(Some("1.2.0"), PluginBlockAction::Disable);
    *guard(&harness.store.refusing) = Some(ErrorCode::ServerUnreachable);
    let harness = harness.restart().await;
    assert!(
        harness.runner.last_start().is_none(),
        "never started, not even for a moment"
    );
    let plugin = &harness.installer.view().plugins[0];
    assert_eq!(plugin.state, PluginState::Stopped);
    assert!(plugin.blocked.is_some());

    harness.store.block(None, PluginBlockAction::Uninstall);
    let harness = harness.restart().await;
    assert!(harness.runner.last_start().is_none());
    assert!(
        !harness.plugins().join(ID).exists(),
        "removed with its data before anything ran"
    );

    // Once a list without the block is adopted, the record of the removal goes too.
    harness.store.unblock();
    let harness = harness.restart().await;
    assert!(harness.installer.view().plugins.is_empty());
}

#[tokio::test]
async fn a_plugin_being_updated_meets_the_blocklist_right_after() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    let hold = std::sync::Arc::new(tokio::sync::Notify::new());
    *guard(&harness.store.hold) = Some(std::sync::Arc::clone(&hold));
    let installer = std::sync::Arc::clone(&harness.installer);
    let update = tokio::spawn(async move { installer.update(ID).await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    harness.store.block(None, PluginBlockAction::Uninstall);
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        harness.installer.apply_blocklist(),
    )
    .await
    .expect("the blocklist pass does not wait for the download");
    *guard(&harness.store.hold) = None;
    hold.notify_one();
    let _ = update.await.unwrap();
    eventually(|| !harness.plugins().join(ID).exists()).await;
    eventually(|| harness.installer.view().plugins[0].blocked.is_some()).await;
    assert_ne!(harness.runner.state(ID), Some(RunState::Running));
}
