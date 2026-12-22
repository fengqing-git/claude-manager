use pretty_assertions::assert_eq;

use super::*;
use crate::disk_locations::tests::{account, location};

fn leftover(location: DiskLocationId, folder: &str, seconds: i64) -> DiskLeftoverRecord {
    DiskLeftoverRecord {
        location,
        folder: folder.to_owned(),
        instance: InstanceId::generate(),
        move_id: None,
        path: "/Volumes/One/Claude Manager Linux".into(),
        account: "Work".into(),
        deleted_at: Timestamp::from_second(seconds).unwrap(),
    }
}

#[test]
fn a_leftover_is_recorded_once_and_forgotten_alone() {
    let mut store = Store::open_in_memory().unwrap();
    assert!(store.disk_leftovers().unwrap().is_empty());
    let place = DiskLocationId::generate();
    let first = leftover(place, "one", 1);
    let copy = DiskLeftoverRecord {
        move_id: Some(Uuid::new_v4()),
        ..leftover(place, "two", 2)
    };
    let elsewhere = leftover(DiskLocationId::generate(), "one", 3);
    store
        .add_disk_leftovers(&[elsewhere.clone(), first.clone(), copy.clone()])
        .unwrap();
    assert_eq!(
        store.disk_leftovers().unwrap(),
        [first.clone(), copy.clone(), elsewhere.clone()]
    );

    let again = DiskLeftoverRecord {
        path: "/Volumes/Two/Claude Manager Linux".into(),
        deleted_at: Timestamp::from_second(4).unwrap(),
        ..first
    };
    store
        .add_disk_leftovers(std::slice::from_ref(&again))
        .unwrap();
    assert_eq!(
        store.disk_leftovers().unwrap(),
        [copy.clone(), elsewhere.clone(), again.clone()]
    );

    store
        .remove_disk_leftovers(std::slice::from_ref(&again))
        .unwrap();
    store.remove_disk_leftovers(&[again]).unwrap();
    assert_eq!(store.disk_leftovers().unwrap(), [copy, elsewhere]);
}

#[test]
fn leftovers_outlast_their_account_and_all_data() {
    let mut store = Store::open_in_memory().unwrap();
    let place = location(&mut store, "/Volumes/One/Claude Manager Linux");
    let deleted = account(&mut store, "Work", Some(place.id));
    let left = DiskLeftoverRecord {
        location: place.id,
        folder: deleted.id.to_string(),
        instance: deleted.id,
        ..leftover(place.id, "", 1)
    };
    store
        .add_disk_leftovers(std::slice::from_ref(&left))
        .unwrap();
    store.delete_instance(deleted.id, false).unwrap();
    assert_eq!(store.disk_leftovers().unwrap(), std::slice::from_ref(&left));

    let erased = store.erase(&[], &[]).unwrap();
    assert_eq!(erased.disk_locations, [place]);
    assert_eq!(store.disk_leftovers().unwrap(), [left]);
}
