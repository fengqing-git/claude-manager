//! The computer stopping half way through: downloading, unpacking, switching releases.

use std::sync::Arc;

use cm_proto::PluginState;
use tokio::sync::Notify;

use crate::plugins::install::ports::RunState;
use crate::plugins::install::release::Release;
use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{BAD_SIGNATURE, Harness, ID, Package, SLUG, eventually};

async fn installed() -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness.install(Vec::new()).await.expect("installed");
    std::fs::write(harness.data().join("notes.txt"), b"mine").unwrap();
    harness
}

#[tokio::test]
async fn starts_again_what_was_running() {
    let harness = installed().await.restart().await;
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    assert_eq!(
        harness.installer.view().plugins[0].state,
        PluginState::Running
    );
    assert_eq!(harness.runner.last_start().unwrap().version, "1.2.0");
}

#[tokio::test]
async fn a_start_has_the_compiled_component_checked_again() {
    let harness = installed().await;
    let compiled = harness.release("1.2.0+1").join(".cm-component.cwasm");
    let made = std::fs::read(&compiled).unwrap();
    // As after an update of the app, whose plugin host no longer takes it.
    std::fs::write(&compiled, b"from another host").unwrap();
    // And a compile the computer did not see through.
    let partial = harness
        .release("1.2.0+1")
        .join(".cm-component.cwasm.4242.partial");
    std::fs::write(&partial, b"half").unwrap();
    let harness = harness.restart().await;
    assert_eq!(std::fs::read(&compiled).unwrap(), made);
    assert!(!partial.exists());
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));

    *guard(&harness.compiler.fails) = true;
    let harness = harness.restart().await;
    // The one there is still tried, and the log says why it was not checked.
    assert_eq!(harness.runner.state(ID), Some(RunState::Running));
    let logs = harness.installer.logs(ID, None).unwrap();
    assert!(
        logs.iter()
            .any(|line| line.message.contains("could not check")),
        "{logs:?}"
    );
}

#[tokio::test]
async fn a_download_stopped_half_way_installs_nothing() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let hold = Arc::new(Notify::new());
    *guard(&harness.store.hold) = Some(hold);
    let installer = Arc::clone(&harness.installer);
    let sha = harness.store.package_now().document.package.sha256;
    let install = tokio::spawn(async move { installer.install(SLUG, &sha, Vec::new()).await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    eventually(|| !Harness::tree(&harness.plugins().join(".downloads")).is_empty()).await;
    install.abort();
    *guard(&harness.store.hold) = None;

    let harness = harness.restart().await;
    assert!(harness.installer.view().plugins.is_empty());
    assert!(!harness.plugins().join(ID).exists());
    assert!(harness.runner.last_start().is_none());
    harness
        .install(Vec::new())
        .await
        .expect("installs after all");
}

#[tokio::test]
async fn an_unpacking_stopped_half_way_is_cleared_away() {
    let harness = Harness::new().await;
    let staged = harness.plugins().join(".staging/unpack-left");
    std::fs::create_dir_all(staged.join("ui")).unwrap();
    std::fs::write(staged.join("ui/index.html"), b"half").unwrap();
    // A release folder no record names, as a rename that happened before the list was written.
    std::fs::create_dir_all(harness.release("1.2.0+1")).unwrap();
    std::fs::write(harness.plugins().join(".write-abc"), b"{").unwrap();
    let harness = harness.restart().await;
    assert!(Harness::tree(&harness.plugins().join(".staging")).is_empty());
    assert!(!harness.plugins().join(ID).exists());
    assert!(!harness.plugins().join(".write-abc").exists());
}

#[tokio::test]
async fn a_switch_stopped_half_way_keeps_the_old_release() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    // The new release was put in place and noted, but the computer stopped before it started.
    let new = Release::new("1.3.0", 1).unwrap();
    std::fs::create_dir_all(harness.release("1.3.0+1")).unwrap();
    std::fs::write(harness.release("1.3.0+1").join("plugin.wasm"), b"half").unwrap();
    harness
        .installer
        .change(|state| state.record_mut(ID).unwrap().pending = Some(new))
        .await
        .unwrap();
    let harness = harness.restart().await;
    let record = harness
        .installer
        .read(|state| state.record(ID).cloned())
        .unwrap();
    assert_eq!(record.current, Release::new("1.2.0", 1).unwrap());
    assert_eq!(record.pending, None);
    assert!(!harness.release("1.3.0+1").exists());
    assert_eq!(harness.runner.last_start().unwrap().version, "1.2.0");
    assert_eq!(
        std::fs::read(harness.data().join("notes.txt")).unwrap(),
        b"mine"
    );
    harness
        .installer
        .update(ID)
        .await
        .expect("updates after all");
}

#[tokio::test]
async fn a_switch_done_but_still_on_trial_is_watched_again() {
    let harness = installed().await;
    harness.store.publish(&Package::new("1.3.0", 1));
    harness.installer.update(ID).await.expect("updated");
    // The daemon stops within the new release's first minute; started again, it keeps failing.
    let runner = Arc::new(crate::plugins::install::testing::FakeRunner::default());
    guard(&runner.crashing).insert("1.3.0".into());
    let harness = harness.restart_with(runner).await;
    eventually(|| {
        harness
            .installer
            .read(|state| state.record(ID).unwrap().current)
            == Release::new("1.2.0", 1).unwrap()
    })
    .await;
    eventually(|| harness.runner.last_start().unwrap().version == "1.2.0").await;
}

#[tokio::test]
async fn a_kept_document_that_no_longer_verifies_does_not_start() {
    let harness = installed().await;
    let envelope = harness.release("1.2.0+1").join(".cm-package.json");
    let mut kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&envelope).unwrap()).unwrap();
    kept["signature"] = serde_json::json!(BAD_SIGNATURE);
    std::fs::write(&envelope, kept.to_string()).unwrap();
    let harness = harness.restart().await;
    assert!(harness.runner.last_start().is_none());
    let plugin = &harness.installer.view().plugins[0];
    assert_eq!(plugin.state, PluginState::Failed);
    assert_eq!(plugin.name, "Weather Helper");
    let logs = harness.installer.logs(ID, None).unwrap();
    assert!(
        logs.iter()
            .any(|line| line.message.contains("did not verify")),
        "{logs:?}"
    );
}

#[tokio::test]
async fn a_damaged_list_is_set_aside_and_nothing_is_deleted() {
    let harness = installed().await;
    std::fs::write(harness.plugins().join("installed.json"), b"{ damaged").unwrap();
    let harness = harness.restart().await;
    assert!(harness.installer.view().plugins.is_empty());
    assert!(harness.release("1.2.0+1").join("plugin.wasm").exists());
    assert_eq!(
        std::fs::read(harness.data().join("notes.txt")).unwrap(),
        b"mine"
    );
    let aside = std::fs::read_dir(harness.plugins())
        .unwrap()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("installed.damaged-")
        });
    assert!(aside, "{:?}", Harness::tree(&harness.plugins()));
}

#[tokio::test]
async fn a_plugin_folder_nothing_names_goes_unless_it_holds_data() {
    let harness = Harness::new().await;
    let stray = "0e9d8c7b-6a5f-4e3d-9c2b-1a0f9e8d7c6b";
    std::fs::create_dir_all(harness.plugins().join(stray).join("1.0.0+1")).unwrap();
    std::fs::create_dir_all(harness.plugins().join(ID).join("data")).unwrap();
    std::fs::write(harness.plugins().join(ID).join("data/notes.txt"), b"mine").unwrap();
    std::fs::create_dir_all(harness.release("1.0.0+1")).unwrap();
    let harness = harness.restart().await;
    assert!(!harness.plugins().join(stray).exists());
    assert_eq!(
        Harness::tree(&harness.plugins().join(ID)),
        ["data/", "data/notes.txt"]
    );
}
