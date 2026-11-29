use cm_model::{BrowserKeyId, InstanceId};

use super::*;

fn legacy(path: &Path, count: usize) -> (Connection, Vec<InstanceId>) {
    let mut conn = Connection::open(path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(path), &MIGRATIONS[..9]).unwrap();
    let ids: Vec<_> = (0..count).map(|_| InstanceId::generate()).collect();
    for (index, id) in ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, timezone, locale, cpus, memory_mib, \
             disk_gib, sort_order, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 'blue', 'UTC', 'en_US.UTF-8', 4, 4096, 32, 0, 0, 0)",
            rusqlite::params![
                id.to_string(),
                i64::try_from(index + 1).unwrap(),
                format!("Legacy {index}")
            ],
        )
        .unwrap();
    }
    (conn, ids)
}

#[test]
fn accounts_created_before_browser_identities_stay_on_version_one() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let (conn, ids) = legacy(&path, 2);
    drop(conn);
    let store = Store::open(&path).unwrap();
    let before: Vec<_> = ids
        .iter()
        .map(|id| store.browser_identity(*id).unwrap())
        .collect();
    assert!(
        before
            .iter()
            .all(|identity| identity.algorithm_version == 1)
    );
    assert_ne!(*before[0].seed, *before[1].seed);
    drop(store);
    let store = Store::open(&path).unwrap();
    for (id, before) in ids.iter().zip(before) {
        let after = store.browser_identity(*id).unwrap();
        assert_eq!(after.algorithm_version, 1);
        assert_eq!(*after.seed, *before.seed);
    }
}

#[test]
fn version_fifteen_upgrade_preserves_identity_keys_and_cleanup_constraints() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let (mut conn, ids) = legacy(&path, 2);
    migrate(&mut conn, Some(&path), &MIGRATIONS[..15]).unwrap();
    let key = BrowserKeyId::generate();
    let pending = BrowserKeyId::generate();
    conn.execute(
        "UPDATE browser_identities SET encryption_version = 1, encryption_key_id = ?2 \
         WHERE instance_id = ?1",
        rusqlite::params![ids[0].to_string(), key.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO browser_key_cleanup(key_id) VALUES (?1)",
        [pending.to_string()],
    )
    .unwrap();
    let store = Store { conn };
    let before = store.browser_identity(ids[0]).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let after = store.browser_identity(ids[0]).unwrap();
    assert_eq!(*after.seed, *before.seed);
    assert_eq!(after.algorithm_version, 1);
    assert_eq!(after.encryption_version, 1);
    assert_eq!(after.encryption_key_id, Some(key));
    let cleanup: Vec<String> = store
        .conn
        .prepare("SELECT key_id FROM browser_key_cleanup ORDER BY key_id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(cleanup, [pending.to_string()]);
    for assignment in [
        "algorithm_version = 0",
        "algorithm_version = 3",
        "seed = X'01'",
        "seed = 'not a blob'",
        "encryption_version = 2",
        "encryption_version = 0",
        "encryption_key_id = NULL",
        "encryption_key_id = 'short'",
    ] {
        assert!(
            store
                .conn
                .execute(
                    &format!("UPDATE browser_identities SET {assignment} WHERE instance_id = ?1"),
                    [ids[0].to_string()],
                )
                .is_err(),
            "{assignment}"
        );
    }
    for key_id in [key, pending] {
        assert!(
            store
                .conn
                .execute(
                    "UPDATE browser_identities SET encryption_version = 1, encryption_key_id = ?2 \
                     WHERE instance_id = ?1",
                    rusqlite::params![ids[1].to_string(), key_id.to_string()],
                )
                .is_err()
        );
    }
    assert!(
        store
            .conn
            .execute(
                "UPDATE browser_identities SET seed = ?2 WHERE instance_id = ?1",
                rusqlite::params![ids[1].to_string(), before.seed.as_slice()],
            )
            .is_err()
    );
    store
        .conn
        .execute("DELETE FROM instances WHERE id = ?1", [ids[0].to_string()])
        .unwrap();
    assert!(store.browser_identity(ids[0]).is_err());
    assert!(
        store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM browser_key_cleanup WHERE key_id = ?1)",
                [key.to_string()],
                |row| row.get::<_, bool>(0)
            )
            .unwrap()
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.browser_identity(ids[1]).unwrap().algorithm_version, 1);
}
