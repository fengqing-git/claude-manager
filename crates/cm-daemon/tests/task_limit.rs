//! The account's limit of Claude's own work at once as a setting (`docs/delegation.md`
//! 〈上限〉), against an in-process daemon with the simulated runtime: the patch rules, keeping
//! it across restarts, and backups. What it limits is tested in the team module.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{ErrorCode, InstancePatch, InstanceTarget, TaskLimitChange, UpdateInstance};
use common::{TestDaemon, backup, fast_timing, ready_instance};

async fn set(
    client: &Client,
    id: InstanceId,
    change: TaskLimitChange,
) -> Result<Option<u32>, cm_proto::ApiError> {
    let view = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                task_limit: Some(change),
                ..InstancePatch::default()
            },
        })
        .await?;
    Ok(view.instance.task_limit)
}

async fn stored(client: &Client, id: InstanceId) -> Option<u32> {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
        .instance
        .task_limit
}

#[tokio::test]
async fn a_number_from_one_to_twenty_or_automatic_is_kept_across_restarts() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let view = ready_instance(&client, "Work").await;
    let id = view.instance.id;
    assert_eq!(view.instance.task_limit, None, "new accounts are automatic");

    assert_eq!(
        set(&client, id, TaskLimitChange::Set(3)).await.unwrap(),
        Some(3)
    );
    assert_eq!(
        set(&client, id, TaskLimitChange::Set(1024)).await.unwrap(),
        Some(1024)
    );
    assert_eq!(
        set(&client, id, TaskLimitChange::Set(3)).await.unwrap(),
        Some(3)
    );
    for wrong in [0, 1025, u32::MAX] {
        let refused = set(&client, id, TaskLimitChange::Set(wrong))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{wrong}");
        assert!(refused.message.contains("1 to 1024"), "{}", refused.message);
    }
    assert_eq!(
        stored(&client, id).await,
        Some(3),
        "a refused patch changes nothing"
    );
    let untouched = client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                lan_access: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(untouched.instance.task_limit, Some(3), "left out, it stays");
    assert!(
        !untouched.status.pending_restart,
        "it applies at once, with no restart"
    );

    drop(client);
    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    assert_eq!(stored(&client, id).await, Some(3));
    assert_eq!(set(&client, id, TaskLimitChange::Auto).await.unwrap(), None);
    assert_eq!(stored(&client, id).await, None);
    daemon.stop().await;
}

#[tokio::test]
async fn backups_carry_it_and_leave_the_key_out_when_automatic() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = ready_instance(&client, "Work").await.instance.id;
    let files = tempfile::tempdir().unwrap();

    let automatic = files.path().join("automatic.cmbackup");
    backup::create(&client, &automatic).await.unwrap();
    let contents = backup::decrypt(&automatic, backup::PASSWORD);
    let account = contents["instances"][0].as_object().unwrap();
    assert!(!account.contains_key("taskLimit"), "{account:?}");

    set(&client, id, TaskLimitChange::Set(5)).await.unwrap();
    let path = files.path().join("limited.cmbackup");
    backup::create(&client, &path).await.unwrap();
    let contents = backup::decrypt(&path, backup::PASSWORD);
    assert_eq!(contents["instances"][0]["taskLimit"], serde_json::json!(5));

    set(&client, id, TaskLimitChange::Auto).await.unwrap();
    backup::restore(&client, &path).await.unwrap();
    assert_eq!(stored(&client, id).await, Some(5));
    backup::restore(&client, &automatic).await.unwrap();
    assert_eq!(
        stored(&client, id).await,
        None,
        "older backups are automatic"
    );
    daemon.stop().await;
}
