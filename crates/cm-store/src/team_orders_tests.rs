use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::NewInstanceRecord;

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

#[test]
fn numbers_are_sequential_per_main_account_and_never_repeat() {
    let mut store = Store::open_in_memory().unwrap();
    let (main, other) = (account(&mut store, "Main"), account(&mut store, "Other"));
    assert_eq!(store.take_team_numbers(main, 3).unwrap(), 1);
    assert_eq!(store.take_team_numbers(main, 1).unwrap(), 4);
    assert_eq!(
        store.take_team_numbers(other, 2).unwrap(),
        1,
        "its own count"
    );
    assert_eq!(store.take_team_numbers(main, 1).unwrap(), 5);
    assert!(store.take_team_numbers(InstanceId::generate(), 1).is_err());
    let settings = store.team_settings(main).unwrap();
    assert!(!settings.enabled, "taking numbers turns nothing on");
}

#[test]
fn the_factory_runs_until_turned_off_and_settings_leave_it_alone() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    assert!(store.team_settings(main).unwrap().factory_running);
    store.set_team_factory(main, false).unwrap();
    assert!(!store.team_settings(main).unwrap().factory_running);
    store
        .set_team_settings(&crate::TeamSettingsRecord {
            instance: main,
            enabled: true,
            helpers: Vec::new(),
            agents: Vec::new(),
            factory_running: true,
        })
        .unwrap();
    let settings = store.team_settings(main).unwrap();
    assert!(settings.enabled);
    assert!(!settings.factory_running, "team.set does not switch it");
    store.set_team_factory(main, true).unwrap();
    assert!(store.team_settings(main).unwrap().factory_running);
    assert!(
        store
            .set_team_factory(InstanceId::generate(), true)
            .is_err()
    );
}

#[test]
fn history_is_appended_in_order_and_goes_with_the_task() {
    let mut store = Store::open_in_memory().unwrap();
    let at = Timestamp::from_millisecond(1_000).unwrap();
    store
        .add_team_history("t0001", "created", "{\"by\":\"leader\"}", at)
        .unwrap();
    store
        .add_team_history("t0001", "attempt", "{\"n\":1}", at)
        .unwrap();
    store.add_team_history("t0002", "review", "{}", at).unwrap();
    for kind in ["retry", "cancelled"] {
        store.add_team_history("t0001", kind, "{}", at).unwrap();
    }
    let kinds: Vec<String> = store
        .team_history("t0001")
        .unwrap()
        .into_iter()
        .map(|entry| entry.kind)
        .collect();
    assert_eq!(kinds, ["created", "attempt", "retry", "cancelled"]);
    assert!(
        store
            .add_team_history("t0001", "rewrite", "{}", at)
            .is_err(),
        "only known kinds"
    );
    store.delete_team_job("t0001").unwrap();
    assert!(store.team_history("t0001").unwrap().is_empty());
    assert_eq!(store.team_history("t0002").unwrap().len(), 1);
}

#[test]
fn history_keeps_the_newest_entries() {
    let mut store = Store::open_in_memory().unwrap();
    let at = Timestamp::UNIX_EPOCH;
    for index in 0..MAX_TEAM_HISTORY + 5 {
        store
            .add_team_history("t0001", "attempt", &index.to_string(), at)
            .unwrap();
    }
    let kept = store.team_history("t0001").unwrap();
    assert_eq!(kept.len(), MAX_TEAM_HISTORY);
    assert_eq!(kept[0].body, "5");
}
