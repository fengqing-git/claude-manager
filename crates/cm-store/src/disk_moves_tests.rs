use cm_model::Instance;
use pretty_assertions::assert_eq;

use super::*;
use crate::disk_locations::tests::{account, location};

const MOVE: Uuid = Uuid::from_u128(0x0f4e_2c1a_7b3d_4e5f_8a9b_1c2d_3e4f_5a6b);

/// An account with its disk in the data folder, and a move of it to a location.
fn begun(store: &mut Store, step: DiskMoveStep) -> (Instance, DiskMoveRecord) {
    let account = account(store, "Work", None);
    let to = location(store, "/Volumes/One/Claude Manager Linux");
    let record = DiskMoveRecord {
        instance: account.id,
        move_id: MOVE,
        from: None,
        to: Some(to.id),
        step,
        started_at: Timestamp::UNIX_EPOCH,
        total_bytes: None,
        error: None,
    };
    store.begin_disk_move(&record).unwrap();
    (account, record)
}

/// Where the database has the account's disk.
fn disk_of(store: &Store, account: &Instance) -> Option<DiskLocationId> {
    store.instance(account.id).unwrap().unwrap().disk_location
}

fn save(store: &mut Store, account: &Instance, step: DiskMoveStep) -> Result<(), StoreError> {
    store.save_disk_move(account.id, MOVE, step, None, None)
}

#[test]
fn every_step_reads_back_as_it_was_written() {
    let mut store = Store::open_in_memory().unwrap();
    let (account, record) = begun(&mut store, DiskMoveStep::Holding);
    assert_eq!(store.disk_moves().unwrap(), std::slice::from_ref(&record));
    for step in DiskMoveStep::ALL.iter().copied() {
        assert_eq!(step.as_str().parse::<DiskMoveStep>().unwrap(), step);
        if step == DiskMoveStep::Confirming {
            store.switch_disk(account.id, MOVE).unwrap();
        }
        let error = format!("stopped at {}", step.as_str());
        store
            .save_disk_move(account.id, MOVE, step, Some(3 << 40), Some(&error))
            .unwrap();
        let expected = DiskMoveRecord {
            step,
            total_bytes: Some(3 << 40),
            error: Some(error),
            ..record.clone()
        };
        assert_eq!(store.disk_moves().unwrap(), [expected]);
        assert_eq!(
            disk_of(&store, &account),
            if step.is_switched() { record.to } else { None }
        );
    }
    store.end_disk_move(account.id, MOVE).unwrap();
    assert!(store.disk_moves().unwrap().is_empty());
    assert_eq!(disk_of(&store, &account), record.to);
}

#[test]
fn a_move_starts_where_the_disk_is_and_only_once() {
    let mut store = Store::open_in_memory().unwrap();
    let (work, record) = begun(&mut store, DiskMoveStep::Holding);
    let again = DiskMoveRecord {
        move_id: Uuid::from_u128(2),
        ..record.clone()
    };
    assert!(matches!(
        store.begin_disk_move(&again),
        Err(StoreError::DiskMoveInProgress)
    ));

    let other = account(&mut store, "Home", None);
    let of_other = DiskMoveRecord {
        instance: other.id,
        ..again
    };
    let refused = [
        // The disk is not there.
        DiskMoveRecord {
            from: record.to,
            to: None,
            ..of_other.clone()
        },
        // Nowhere to go.
        DiskMoveRecord {
            to: None,
            ..of_other.clone()
        },
        DiskMoveRecord {
            step: DiskMoveStep::Confirming,
            ..of_other.clone()
        },
    ];
    for record in refused {
        assert!(matches!(
            store.begin_disk_move(&record),
            Err(StoreError::DiskMoveMismatch)
        ));
    }
    let gone = DiskMoveRecord {
        instance: InstanceId::generate(),
        ..of_other.clone()
    };
    assert!(matches!(
        store.begin_disk_move(&gone),
        Err(StoreError::NotFound {
            what: "account",
            ..
        })
    ));
    let unknown = DiskMoveRecord {
        to: Some(DiskLocationId::generate()),
        ..of_other.clone()
    };
    assert!(store.begin_disk_move(&unknown).is_err());
    assert_eq!(store.disk_moves().unwrap(), [record]);
    store.begin_disk_move(&of_other).unwrap();

    store.delete_instance(work.id, false).unwrap();
    assert_eq!(store.disk_moves().unwrap(), [of_other]);
}

#[test]
fn only_the_switch_gives_the_account_its_new_disk() {
    let mut store = Store::open_in_memory().unwrap();
    let (account, record) = begun(&mut store, DiskMoveStep::Verifying);
    assert!(matches!(
        store.switch_disk(account.id, MOVE),
        Err(StoreError::DiskMoveMismatch)
    ));
    for step in [DiskMoveStep::Confirming, DiskMoveStep::RemovingOld] {
        assert!(matches!(
            save(&mut store, &account, step),
            Err(StoreError::DiskMoveMismatch)
        ));
    }
    assert!(matches!(
        store.switch_disk_back(account.id, MOVE),
        Err(StoreError::DiskMoveMismatch)
    ));
    assert_eq!(store.disk_moves().unwrap(), std::slice::from_ref(&record));
    assert_eq!(disk_of(&store, &account), None);

    save(&mut store, &account, DiskMoveStep::Switching).unwrap();
    store.switch_disk(account.id, MOVE).unwrap();
    assert_eq!(disk_of(&store, &account), record.to);
    let switched = DiskMoveRecord {
        step: DiskMoveStep::Confirming,
        ..record
    };
    assert_eq!(store.disk_moves().unwrap(), std::slice::from_ref(&switched));
    // Once it has the new disk, the move goes no further back than the way back.
    for step in [DiskMoveStep::Copying, DiskMoveStep::Switching] {
        assert!(matches!(
            save(&mut store, &account, step),
            Err(StoreError::DiskMoveMismatch)
        ));
    }
    assert!(matches!(
        store.switch_disk(account.id, MOVE),
        Err(StoreError::DiskMoveMismatch)
    ));
    assert_eq!(store.disk_moves().unwrap(), [switched]);
}

#[test]
fn the_way_back_ends_once_the_old_disk_is_being_removed() {
    let mut store = Store::open_in_memory().unwrap();
    let (account, record) = begun(&mut store, DiskMoveStep::Switching);
    store.switch_disk(account.id, MOVE).unwrap();
    store.switch_disk_back(account.id, MOVE).unwrap();
    assert_eq!(disk_of(&store, &account), None);
    assert!(store.disk_moves().unwrap().is_empty());

    store.begin_disk_move(&record).unwrap();
    store.switch_disk(account.id, MOVE).unwrap();
    save(&mut store, &account, DiskMoveStep::RemovingOld).unwrap();
    assert!(matches!(
        store.switch_disk_back(account.id, MOVE),
        Err(StoreError::DiskMoveMismatch)
    ));
    assert_eq!(disk_of(&store, &account), record.to);
}

/// The account and its move change together or not at all.
#[test]
fn a_switch_that_fails_changes_neither_table() {
    let mut store = Store::open_in_memory().unwrap();
    let (account, record) = begun(&mut store, DiskMoveStep::Switching);
    let fail_on = |store: &Store, change: &str| {
        store
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER broken BEFORE {change} ON disk_moves \
                 BEGIN SELECT RAISE(ABORT, 'broken'); END;"
            ))
            .unwrap();
    };
    let mend = |store: &Store| store.conn.execute_batch("DROP TRIGGER broken").unwrap();

    fail_on(&store, "UPDATE");
    assert!(matches!(
        store.switch_disk(account.id, MOVE),
        Err(StoreError::Sqlite(_))
    ));
    assert_eq!(disk_of(&store, &account), None);
    assert_eq!(store.disk_moves().unwrap(), std::slice::from_ref(&record));
    mend(&store);

    store.switch_disk(account.id, MOVE).unwrap();
    let switched = store.disk_moves().unwrap();
    fail_on(&store, "DELETE");
    assert!(matches!(
        store.switch_disk_back(account.id, MOVE),
        Err(StoreError::Sqlite(_))
    ));
    assert_eq!(disk_of(&store, &account), record.to);
    assert_eq!(store.disk_moves().unwrap(), switched);
    mend(&store);
}

#[test]
fn a_move_that_is_not_the_accounts_changes_nothing() {
    let mut store = Store::open_in_memory().unwrap();
    let (account, record) = begun(&mut store, DiskMoveStep::Switching);
    let other = Uuid::from_u128(2);
    let results = [
        store.save_disk_move(account.id, other, DiskMoveStep::Copying, None, None),
        store.switch_disk(account.id, other),
        store.switch_disk_back(account.id, other),
        store.end_disk_move(account.id, other),
    ];
    for result in results {
        assert!(matches!(
            result,
            Err(StoreError::NotFound {
                what: "disk move",
                ..
            })
        ));
    }
    assert_eq!(store.disk_moves().unwrap(), std::slice::from_ref(&record));

    // Nor does one that no longer fits where the account's disk is.
    store
        .conn
        .execute(
            "UPDATE instances SET disk_location_id = ?2 WHERE id = ?1",
            params![
                account.id.to_string(),
                record.to.map(|location| location.to_string())
            ],
        )
        .unwrap();
    for result in [
        store.switch_disk(account.id, MOVE),
        store.end_disk_move(account.id, MOVE),
    ] {
        assert!(matches!(result, Err(StoreError::DiskMoveMismatch)));
    }
    assert_eq!(store.disk_moves().unwrap(), [record]);
}
