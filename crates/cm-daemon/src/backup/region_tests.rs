//! Whether an account's time zone and language follow its proxy, in backups: what the person said
//! comes back, and what the proxy confirmed never does.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashMap};

use cm_model::{Instance, Timezone};
use cm_platform::MemoryStore;
use cm_store::{Region, RegionFollow, Store};
use jiff::Timestamp;
use serde_json::Value;

use super::Payload;
use crate::backup::apply::{apply, backup_settings};
use crate::backup::fixtures::{decode_value, json_of, payload};

/// Restores a backup of one account; returns that as it is stored now.
fn restore(store: &mut Store, backup: &Payload) -> Instance {
    let (secrets, scans) = (MemoryStore::new(), HashMap::new());
    let applied = apply(store, &secrets, backup, &scans, Timestamp::UNIX_EPOCH).unwrap();
    applied.unwrap().instances.remove(0)
}

fn backup(store: &Store) -> Payload {
    Payload::new(
        backup_settings(store).unwrap(),
        BTreeMap::new(),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap()
}

#[test]
fn the_persons_choice_comes_back_without_the_confirmation() {
    for (follow, told) in [
        (RegionFollow::Both, Some(true)),
        (RegionFollow::Own, Some(false)),
        (RegionFollow::Timezone, None),
    ] {
        let mut here = Store::open_in_memory().unwrap();
        let account = restore(&mut here, &payload());
        let region = Region {
            follow,
            confirmed_by: account.proxy_id,
            before: Some(Timezone::utc()),
        };
        let account = here.update_with_region(&account, &region).unwrap();
        assert!(account.is_timezone_settled);

        let json = json_of(&backup(&here));
        assert_eq!(json["version"], 1);
        let saved = json["instances"][0].as_object().unwrap();
        let choice = saved.get("followProxyRegion");
        assert_eq!(choice, told.map(Value::Bool).as_ref(), "or left out");
        assert!(!saved.contains_key("isTimezoneSettled"));

        let backup = decode_value(&json).unwrap();
        let mut elsewhere = Store::open_in_memory().unwrap();
        for store in [&mut elsewhere, &mut here] {
            let restored = restore(store, &backup);
            assert_eq!(restored.id, account.id);
            assert_eq!(restored.follow_proxy_region, told);
            assert_eq!(restored.is_timezone_settled, told == Some(false));
            let (_, region) = store.region(account.id).unwrap().unwrap();
            let expected = Region {
                follow: RegionFollow::said(told),
                ..Region::default()
            };
            assert_eq!(region, expected);
        }
    }
}

#[test]
fn older_backups_say_nothing_of_it() {
    let mut json = json_of(&payload());
    let saved = json["instances"][0].as_object_mut().unwrap();
    assert!(saved.remove("followProxyRegion").is_some());
    let mut store = Store::open_in_memory().unwrap();
    let restored = restore(&mut store, &decode_value(&json).unwrap());
    assert_eq!(restored.follow_proxy_region, None);
    assert!(!restored.is_timezone_settled);
}
