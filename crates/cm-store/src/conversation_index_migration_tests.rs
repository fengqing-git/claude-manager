use cm_model::InstanceId;
use jiff::Timestamp;

use super::*;

/// The schema before `0040_conversation_index.sql`, which runs 39th (`docs/data-model.md`).
const BEFORE: usize = 38;

fn has_table(conn: &Connection, name: &str) -> bool {
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
        .unwrap()
        .exists([name])
        .unwrap()
}

#[test]
fn accounts_from_before_start_unarranged_and_unlinked() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    assert!(
        !has_table(&conn, "conversation_links"),
        "the migration is the next one"
    );
    assert!(has_table(&conn, "conversation_labels"));
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options) \
         VALUES (?1, 1, 'Work', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, 0, \
         '[]')",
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
    assert!(store.conversation_project_order(id).unwrap().is_empty());
    assert!(store.conversation_links(id).unwrap().is_empty());
    store
        .set_conversation_project_order(id, &["/Users/me/app".to_owned()])
        .unwrap();
    store
        .link_conversation(
            id,
            "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70",
            "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f",
            Some("Review"),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.conversation_project_order(id).unwrap(),
        ["/Users/me/app"]
    );
    assert_eq!(store.conversation_links(id).unwrap().len(), 1);
}
