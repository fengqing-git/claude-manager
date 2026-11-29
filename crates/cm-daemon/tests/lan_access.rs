//! LAN access as a setting, against an in-process daemon with the simulated runtime: off for
//! new accounts, switched at once without a restart, kept across daemon restarts, and turned
//! off by a restore. `tests/lan_access_logs.rs` follows a change into a real account runtime.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    InstancePatch, InstanceState, InstanceTarget, InstanceView, StartInstance, UpdateInstance,
};
use common::{TestDaemon, backup, fast_timing, ready_instance};

async fn set_lan_access(client: &Client, id: InstanceId, enabled: bool) -> InstanceView {
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                lan_access: Some(enabled),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap()
}

async fn stored(client: &Client, id: InstanceId) -> bool {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance
        .lan_access
}

#[tokio::test]
async fn new_accounts_start_without_it_and_a_change_needs_no_restart() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Work").await;
    let id = view.instance.id;
    assert!(!view.instance.lan_access);
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();

    let view = set_lan_access(&client, id, true).await;
    assert!(view.instance.lan_access);
    assert_eq!(view.status.state, InstanceState::Running);
    assert!(!view.status.pending_restart, "it applies at once");
    assert!(stored(&client, id).await);
    let listed = client.call::<method::InstanceList>(()).await.unwrap();
    assert!(listed[0].instance.lan_access);

    drop(client);
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert!(stored(&client, id).await, "kept across restarts");

    let view = set_lan_access(&client, id, false).await;
    assert!(!view.instance.lan_access);
    assert!(!stored(&client, id).await);
    daemon.stop().await;
}

#[tokio::test]
async fn backups_leave_it_out_and_a_restore_turns_it_off() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    set_lan_access(&client, id, true).await;
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("settings.cmbackup");
    backup::create(&client, &path).await.unwrap();
    let contents = backup::decrypt(&path, backup::PASSWORD);
    let account = contents["instances"][0].as_object().unwrap();
    assert!(!account.contains_key("lanAccess"), "{account:?}");
    assert!(stored(&client, id).await, "a backup changes nothing");

    let report = backup::restore(&client, &path).await.unwrap();
    assert_eq!(report.accounts.len(), 1);
    assert!(!stored(&client, id).await, "the user turns it on again");
    daemon.stop().await;
}
