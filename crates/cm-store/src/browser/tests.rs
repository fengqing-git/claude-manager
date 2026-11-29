#![allow(clippy::unwrap_used)]

use cm_model::{Environment, InstanceId, InstanceName, Resources};
use jiff::Timestamp;

use super::*;
use crate::NewInstanceRecord;

fn create(store: &mut Store, name: &str) -> InstanceId {
    store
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
        .id
}

#[test]
fn identities_are_distinct_and_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let ids = [
        create(&mut store, "One"),
        create(&mut store, "Two"),
        create(&mut store, "Three"),
    ];
    let identities: Vec<_> = ids
        .iter()
        .map(|id| store.browser_identity(*id).unwrap())
        .collect();
    for a in 0..3 {
        for b in a + 1..3 {
            assert_ne!(*identities[a].seed, *identities[b].seed);
        }
    }
    drop(store);
    let store = Store::open(&path).unwrap();
    for (id, before) in ids.iter().zip(&identities) {
        let after = store.browser_identity(*id).unwrap();
        assert_eq!(*before.seed, *after.seed);
        assert_eq!(after.algorithm_version, BROWSER_FINGERPRINT_VERSION);
        assert_eq!(after.algorithm_version, 2);
        assert_eq!(after.encryption_version, 0);
    }
}

#[test]
fn missing_or_damaged_identity_is_never_replaced() {
    let mut store = Store::open_in_memory().unwrap();
    let id = create(&mut store, "One");
    store
        .conn
        .pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE browser_identities SET seed = X'01' WHERE instance_id = ?1",
            [id.to_string()],
        )
        .unwrap();
    assert!(matches!(
        store.browser_identity(id),
        Err(StoreError::Corrupt(_))
    ));
    store
        .conn
        .execute(
            "DELETE FROM browser_identities WHERE instance_id = ?1",
            [id.to_string()],
        )
        .unwrap();
    assert!(matches!(
        store.browser_identity(id),
        Err(StoreError::Corrupt(_))
    ));
    let count: u32 = store
        .conn
        .query_row("SELECT COUNT(*) FROM browser_identities", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn deleting_an_account_deletes_only_its_identity() {
    let mut store = Store::open_in_memory().unwrap();
    let first = create(&mut store, "One");
    let second = create(&mut store, "Two");
    let before = store.browser_identity(second).unwrap();
    store.delete_instance(first, false).unwrap();
    assert!(store.browser_identity(first).is_err());
    assert_eq!(*before.seed, *store.browser_identity(second).unwrap().seed);
}

#[test]
fn importing_an_account_creates_a_new_identity_and_restore_preserves_existing_identity() {
    let mut source = Store::open_in_memory().unwrap();
    let id = create(&mut source, "One");
    let original = source.browser_identity(id).unwrap();
    let records = crate::RestoreRecords {
        proxies: Vec::new(),
        instances: vec![source.instance(id).unwrap().unwrap()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: cm_model::Slot::new(2).unwrap(),
        preferences: source.load_preferences().unwrap(),
        restored_at: Timestamp::now(),
    };
    let mut target = Store::open_in_memory().unwrap();
    {
        let _uncommitted = target.stage_restore(&records).unwrap();
    }
    assert!(target.instance(id).unwrap().is_none());
    assert!(target.browser_identity(id).is_err());
    target.stage_restore(&records).unwrap().commit().unwrap();
    let imported = target.browser_identity(id).unwrap();
    assert_ne!(*original.seed, *imported.seed);
    target.stage_restore(&records).unwrap().commit().unwrap();
    assert_eq!(*imported.seed, *target.browser_identity(id).unwrap().seed);
}

#[test]
fn account_copy_preserves_identity_atomically_without_changing_the_source() {
    let mut source = Store::open_in_memory().unwrap();
    let id = create(&mut source, "Source");
    let original = source.browser_identity(id).unwrap();
    let records = crate::RestoreRecords {
        proxies: Vec::new(),
        instances: vec![source.instance(id).unwrap().unwrap()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: cm_model::Slot::new(2).unwrap(),
        preferences: source.load_preferences().unwrap(),
        restored_at: Timestamp::now(),
    };
    let mut copied = original.clone();
    copied.encryption_version = BROWSER_ENCRYPTION_VERSION;
    copied.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    let mut target = Store::open_in_memory().unwrap();
    {
        let mut stage = target.stage_restore(&records).unwrap();
        stage.restore_browser_identity(id, &copied).unwrap();
    }
    assert!(target.instance(id).unwrap().is_none());
    assert!(target.browser_identity(id).is_err());
    let mut stage = target.stage_restore(&records).unwrap();
    stage.restore_browser_identity(id, &copied).unwrap();
    assert!(stage.restore_browser_identity(id, &copied).is_err());
    stage.commit().unwrap();
    let imported = target.browser_identity(id).unwrap();
    assert_eq!(*imported.seed, *original.seed);
    assert_eq!(imported.encryption_version, BROWSER_ENCRYPTION_VERSION);
    assert_eq!(*source.browser_identity(id).unwrap().seed, *original.seed);
    assert_eq!(source.browser_identity(id).unwrap().encryption_version, 0);

    let mut stage = target.stage_restore(&records).unwrap();
    assert!(stage.restore_browser_identity(id, &copied).is_err());
}

#[test]
fn account_copy_refuses_seed_collisions_and_unknown_encryption_versions() {
    let mut source = Store::open_in_memory().unwrap();
    let id = create(&mut source, "Source");
    let mut copied = source.browser_identity(id).unwrap();
    copied.encryption_version = BROWSER_ENCRYPTION_VERSION;
    copied.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    let records = crate::RestoreRecords {
        proxies: Vec::new(),
        instances: vec![source.instance(id).unwrap().unwrap()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: cm_model::Slot::new(3).unwrap(),
        preferences: source.load_preferences().unwrap(),
        restored_at: Timestamp::now(),
    };
    let mut target = Store::open_in_memory().unwrap();
    let other = create(&mut target, "Other");
    let mut records = records;
    records.instances[0].slot = cm_model::Slot::new(2).unwrap();
    copied.seed = target.browser_identity(other).unwrap().seed;
    {
        let mut stage = target.stage_restore(&records).unwrap();
        assert!(stage.restore_browser_identity(id, &copied).is_err());
    }
    assert!(target.instance(id).unwrap().is_none());
    copied.encryption_version += 1;
    let mut stage = target.stage_restore(&records).unwrap();
    assert!(stage.restore_browser_identity(id, &copied).is_err());
}

#[test]
fn account_copies_preserve_both_supported_versions_after_reopening() {
    for version in [1, 2] {
        let mut source = Store::open_in_memory().unwrap();
        let id = create(&mut source, "Source");
        source
            .conn
            .execute(
                "UPDATE browser_identities SET algorithm_version = ?2 WHERE instance_id = ?1",
                params![id.to_string(), version],
            )
            .unwrap();
        let original = source.browser_identity(id).unwrap();
        let records = crate::RestoreRecords {
            proxies: Vec::new(),
            instances: vec![source.instance(id).unwrap().unwrap()],
            folders: Vec::new(),
            port_forwards: Vec::new(),
            next_slot: cm_model::Slot::new(2).unwrap(),
            preferences: source.load_preferences().unwrap(),
            restored_at: Timestamp::now(),
        };
        let mut copied = original.clone();
        copied.encryption_version = BROWSER_ENCRYPTION_VERSION;
        copied.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let mut target = Store::open(&path).unwrap();
        let mut stage = target.stage_restore(&records).unwrap();
        stage.restore_browser_identity(id, &copied).unwrap();
        stage.commit().unwrap();
        drop(target);
        let mut target = Store::open(&path).unwrap();
        target.stage_restore(&records).unwrap().commit().unwrap();
        let imported = target.browser_identity(id).unwrap();
        assert_eq!(imported.algorithm_version, version);
        assert_eq!(*imported.seed, *original.seed);
        assert_eq!(imported.encryption_version, copied.encryption_version);
        assert_eq!(imported.encryption_key_id, copied.encryption_key_id);
        assert_eq!(
            source.browser_identity(id).unwrap().algorithm_version,
            version
        );
        assert_eq!(*source.browser_identity(id).unwrap().seed, *original.seed);
    }
}

#[test]
fn unknown_versions_cannot_be_read_or_imported() {
    let mut source = Store::open_in_memory().unwrap();
    let id = create(&mut source, "Source");
    let mut identity = source.browser_identity(id).unwrap();
    identity.encryption_version = BROWSER_ENCRYPTION_VERSION;
    identity.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    let records = crate::RestoreRecords {
        proxies: Vec::new(),
        instances: vec![source.instance(id).unwrap().unwrap()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: cm_model::Slot::new(2).unwrap(),
        preferences: source.load_preferences().unwrap(),
        restored_at: Timestamp::now(),
    };
    source
        .conn
        .pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    for version in [0, 3, u32::MAX] {
        source
            .conn
            .execute(
                "UPDATE browser_identities SET algorithm_version = ?2 WHERE instance_id = ?1",
                params![id.to_string(), version],
            )
            .unwrap();
        assert!(matches!(
            source.browser_identity(id),
            Err(StoreError::Corrupt(_))
        ));
        identity.algorithm_version = version;
        let mut target = Store::open_in_memory().unwrap();
        let mut stage = target.stage_restore(&records).unwrap();
        assert!(stage.restore_browser_identity(id, &identity).is_err());
    }
}
