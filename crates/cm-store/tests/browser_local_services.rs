#![allow(clippy::unwrap_used)]

use cm_model::{
    BrowserLocalServiceTarget as Target, Environment, InstanceId, InstanceName, Locale, Resources,
    Timezone,
};
use cm_store::{BrowserLocalServiceRecord, NewInstanceRecord, Store, StoreError};
use jiff::Timestamp;

fn account(store: &mut Store, name: &str) -> InstanceId {
    store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::generate(
                cm_model::HardwareArch::host(),
                [0x22; 32],
                &[],
            )
            .expect("the catalog builds a profile"),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap()
        .id
}

fn rule(instance: InstanceId, target: Target, port: u16) -> BrowserLocalServiceRecord {
    BrowserLocalServiceRecord {
        instance,
        target,
        port,
        enabled: true,
    }
}

#[test]
fn new_accounts_have_no_permissions_and_equal_ports_stay_separate() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    assert!(store.browser_local_services(first).unwrap().is_empty());
    for record in [
        rule(first, Target::Guest, 3000),
        rule(first, Target::Host, 3000),
        rule(second, Target::Guest, 3000),
    ] {
        store.set_browser_local_service(&record).unwrap();
    }
    let mut disabled = rule(first, Target::Host, 3000);
    disabled.enabled = false;
    store.set_browser_local_service(&disabled).unwrap();
    assert_eq!(
        store.browser_local_services(first).unwrap(),
        vec![rule(first, Target::Guest, 3000), disabled]
    );
    assert_eq!(
        store.browser_local_services(second).unwrap(),
        vec![rule(second, Target::Guest, 3000)]
    );
    store
        .remove_browser_local_service(first, Target::Guest, 3000)
        .unwrap();
    assert_eq!(store.browser_local_services(first).unwrap().len(), 1);
    assert_eq!(store.browser_local_services(second).unwrap().len(), 1);
}

#[test]
fn port_zero_and_an_unknown_account_are_rejected_by_the_database() {
    let mut store = Store::open_in_memory().unwrap();
    let instance = account(&mut store, "First");
    assert!(
        store
            .set_browser_local_service(&rule(instance, Target::Host, 0))
            .is_err()
    );
    assert!(
        store
            .set_browser_local_service(&rule(InstanceId::generate(), Target::Guest, 3000))
            .is_err()
    );
    assert!(store.browser_local_services(instance).unwrap().is_empty());
}

#[test]
fn global_capacity_applies_to_new_rules_but_not_existing_switches() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    for port in 3000..3064 {
        store
            .set_browser_local_service(&rule(first, Target::Guest, port))
            .unwrap();
    }
    assert!(matches!(
        store.set_browser_local_service(&rule(second, Target::Host, 3000)),
        Err(StoreError::BrowserLocalServiceLimit)
    ));
    let mut changed = rule(first, Target::Guest, 3000);
    changed.enabled = false;
    store.set_browser_local_service(&changed).unwrap();
    assert!(!store.browser_local_services(first).unwrap()[0].enabled);
    store
        .remove_browser_local_service(first, Target::Guest, 3001)
        .unwrap();
    store
        .set_browser_local_service(&rule(second, Target::Host, 3000))
        .unwrap();
}

#[test]
fn grants_persist_and_erasing_an_account_cannot_leave_its_permissions_behind() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let (first, second) = {
        let mut store = Store::open(&path).unwrap();
        let first = account(&mut store, "First");
        let second = account(&mut store, "Second");
        store
            .set_browser_local_service(&rule(first, Target::Guest, 3000))
            .unwrap();
        store
            .set_browser_local_service(&rule(second, Target::Host, 3000))
            .unwrap();
        (first, second)
    };
    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.browser_local_services(first).unwrap(),
        vec![rule(first, Target::Guest, 3000)]
    );
    store.erase(&[first], &[]).unwrap();
    assert!(store.browser_local_services(first).unwrap().is_empty());
    assert_eq!(
        store.browser_local_services(second).unwrap(),
        vec![rule(second, Target::Host, 3000)]
    );
}

#[test]
fn restoring_an_existing_account_revokes_only_its_grants_and_rollback_preserves_them() {
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    store
        .set_browser_local_service(&rule(first, Target::Host, 3000))
        .unwrap();
    store
        .set_browser_local_service(&rule(second, Target::Host, 3000))
        .unwrap();
    let records = cm_store::RestoreRecords {
        proxies: Vec::new(),
        instances: vec![store.instance(first).unwrap().unwrap()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: store.next_slot().unwrap(),
        preferences: store.load_preferences().unwrap(),
        restored_at: Timestamp::UNIX_EPOCH,
    };
    drop(store.stage_restore(&records).unwrap());
    assert_eq!(
        store.browser_local_services(first).unwrap(),
        vec![rule(first, Target::Host, 3000)]
    );
    store.stage_restore(&records).unwrap().commit().unwrap();
    assert!(store.browser_local_services(first).unwrap().is_empty());
    assert_eq!(
        store.browser_local_services(second).unwrap(),
        vec![rule(second, Target::Host, 3000)]
    );
}
