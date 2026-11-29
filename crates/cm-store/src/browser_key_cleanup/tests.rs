#![allow(clippy::unwrap_used)]

use cm_model::{BrowserKeyId, Environment, InstanceId, InstanceName, Resources};
use jiff::Timestamp;

use crate::{NewInstanceRecord, Store};

fn account(store: &mut Store, name: &str, key: Option<BrowserKeyId>) -> InstanceId {
    let id = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::now(),
        })
        .unwrap()
        .id;
    if let Some(key) = key {
        store.conn.execute("UPDATE browser_identities SET encryption_version=1,encryption_key_id=?2 WHERE instance_id=?1",rusqlite::params![id.to_string(),key.to_string()]).unwrap();
    }
    id
}

#[test]
fn account_cascade_queues_only_its_own_key_and_acknowledges_once() {
    let mut store = Store::open_in_memory().unwrap();
    let first_key = BrowserKeyId::generate();
    let second_key = BrowserKeyId::generate();
    let first = account(&mut store, "First", Some(first_key));
    let second = account(&mut store, "Second", Some(second_key));
    let legacy = account(&mut store, "Legacy", None);
    store.delete_instance(first, false).unwrap();
    store.delete_instance(legacy, false).unwrap();
    assert_eq!(store.pending_browser_key_cleanup().unwrap(), [first_key]);
    assert_eq!(
        store.browser_identity(second).unwrap().encryption_key_id,
        Some(second_key)
    );
    assert!(store.complete_browser_key_cleanup(first_key).unwrap());
    assert!(!store.complete_browser_key_cleanup(first_key).unwrap());
    assert!(store.pending_browser_key_cleanup().unwrap().is_empty());
}

#[test]
fn rolled_back_account_deletion_does_not_queue_a_live_key() {
    let mut store = Store::open_in_memory().unwrap();
    let key = BrowserKeyId::generate();
    let id = account(&mut store, "Preserved", Some(key));
    {
        let tx = store.conn.transaction().unwrap();
        tx.execute("DELETE FROM instances WHERE id=?1", [id.to_string()])
            .unwrap();
    }
    assert!(store.instance(id).unwrap().is_some());
    assert_eq!(
        store.browser_identity(id).unwrap().encryption_key_id,
        Some(key)
    );
    assert!(store.pending_browser_key_cleanup().unwrap().is_empty());
}

#[test]
fn reset_queues_deleted_keys_in_its_transaction_and_keeps_other_accounts() {
    let mut store = Store::open_in_memory().unwrap();
    let deleted_key = BrowserKeyId::generate();
    let kept_key = BrowserKeyId::generate();
    let deleted = account(&mut store, "Deleted", Some(deleted_key));
    let kept = account(&mut store, "Kept", Some(kept_key));
    store.erase(&[deleted], &[]).unwrap();
    assert_eq!(store.pending_browser_key_cleanup().unwrap(), [deleted_key]);
    assert_eq!(
        store.browser_identity(kept).unwrap().encryption_key_id,
        Some(kept_key)
    );
}

#[test]
fn in_use_reference_is_not_returned_or_acknowledged_and_queued_ids_cannot_be_reused() {
    let mut store = Store::open_in_memory().unwrap();
    let key = BrowserKeyId::generate();
    let id = account(&mut store, "Live", Some(key));
    store
        .conn
        .execute(
            "INSERT INTO browser_key_cleanup(key_id) VALUES(?1)",
            [key.to_string()],
        )
        .unwrap();
    assert!(store.pending_browser_key_cleanup().unwrap().is_empty());
    assert!(!store.complete_browser_key_cleanup(key).unwrap());
    store.delete_instance(id, false).unwrap();
    assert_eq!(store.pending_browser_key_cleanup().unwrap(), [key]);
    let other = account(&mut store, "Other", None);
    assert!(store.conn.execute("UPDATE browser_identities SET encryption_version=1,encryption_key_id=?2 WHERE instance_id=?1",rusqlite::params![other.to_string(),key.to_string()]).is_err());
    store
        .conn
        .execute(
            "DELETE FROM browser_identities WHERE instance_id=?1",
            [other.to_string()],
        )
        .unwrap();
    assert!(store.conn.execute("INSERT INTO browser_identities(instance_id,seed,algorithm_version,encryption_version,encryption_key_id) VALUES(?1,?2,1,1,?3)",rusqlite::params![other.to_string(),[49_u8;32].as_slice(),key.to_string()]).is_err());
}

#[test]
fn pending_key_batches_are_bounded_and_survive_database_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    for n in 0..34 {
        let id = account(
            &mut store,
            &format!("Item {n}"),
            Some(BrowserKeyId::generate()),
        );
        store.delete_instance(id, false).unwrap();
    }
    assert_eq!(store.pending_browser_key_cleanup().unwrap().len(), 32);
    drop(store);
    let mut store = Store::open(&path).unwrap();
    for key in store.pending_browser_key_cleanup().unwrap() {
        assert!(store.complete_browser_key_cleanup(key).unwrap());
    }
    assert_eq!(store.pending_browser_key_cleanup().unwrap().len(), 2);
}
