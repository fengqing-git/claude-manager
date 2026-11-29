use cm_model::InstanceId;

use super::*;

fn has_table(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'ssh_access'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn accounts_from_before_ssh_access_start_without_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..17]).unwrap();
    assert!(!has_table(&conn));
    drop(conn);
    // Version 17 as the released app left it, with an account it created.
    let conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, hardware) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, ?2)",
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
    assert!(has_table(&store.conn));
    assert_eq!(store.list_instances().unwrap().len(), 1);
    assert!(store.list_ssh_access().unwrap().is_empty());
    assert!(!store.is_ssh_access_enabled(id).unwrap());

    assert!(
        store
            .enable_ssh_access(id, jiff::Timestamp::UNIX_EPOCH)
            .unwrap()
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(store.is_ssh_access_enabled(id).unwrap());
}

#[test]
fn the_table_only_takes_existing_accounts_and_one_row_each() {
    let store = Store::open_in_memory().unwrap();
    let stranger = InstanceId::generate().to_string();
    assert!(
        store
            .conn
            .execute("INSERT INTO ssh_access VALUES (?1, 0)", [&stranger])
            .is_err(),
        "the account must exist"
    );
    let columns: Vec<String> = store
        .conn
        .prepare("SELECT name FROM pragma_table_info('ssh_access') ORDER BY cid")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(columns, ["instance_id", "created_at"]);
}
