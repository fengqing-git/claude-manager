use cm_model::InstanceId;

use super::*;

#[test]
fn accounts_from_before_workspaces_start_without_one() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..26]).unwrap();
    // Version 26 as the released app left it, with an account it created.
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2)",
        rusqlite::params![
            id.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    crate::browser::insert(&conn, id).unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    assert_eq!(store.workspace(id).unwrap(), None);
    store
        .record_workspace(
            id,
            "/Users/me/Claude Manager/Work",
            jiff::Timestamp::UNIX_EPOCH,
        )
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.workspace(id).unwrap().unwrap().path,
        "/Users/me/Claude Manager/Work"
    );
}

#[test]
fn the_table_only_takes_existing_accounts() {
    let store = Store::open_in_memory().unwrap();
    let stranger = InstanceId::generate().to_string();
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO workspaces VALUES (?1, '/Users/me/x', 0)",
                [&stranger]
            )
            .is_err(),
        "the account must exist"
    );
}
