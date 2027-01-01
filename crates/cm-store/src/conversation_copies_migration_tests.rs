use cm_model::InstanceId;
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;
use crate::NewConversationCopy;

const CODEX: &str = include_str!("../migrations/0081_codex.sql");
const COPIES: &str = include_str!("../migrations/0083_conversation_copies.sql");
const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const CHILD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

fn with_a_sub_session(conn: &Connection) -> InstanceId {
    let id = insert_account(conn, 1, "Work");
    conn.execute(
        "INSERT INTO conversation_links (instance_id, session_id, parent_id, title, linked_at) \
         VALUES (?1, ?2, ?3, 'Review', 5)",
        rusqlite::params![id.to_string(), CHILD, FIRST],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO conversation_labels (instance_id, session_id, title, pinned_at, updated_at) \
         VALUES (?1, ?2, 'Dispatch', 7, 7)",
        rusqlite::params![id.to_string(), FIRST],
    )
    .unwrap();
    id
}

/// The table is added and nothing else changes: whatever a database held reads as before, no
/// conversation of it is taken for a copy, and it ends as a new one does.
#[test]
fn a_database_from_before_keeps_every_row_and_knows_of_no_copy() {
    let before = version_after(COPIES) - 1;
    assert!(before >= version_after(CODEX));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..before]).unwrap();
    let id = with_a_sub_session(&conn);
    let held = contents(&conn);
    assert!(!held.contains_key("conversation_copies"));
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &held {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    assert!(store.conversation_copies(id).unwrap().is_empty());
    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(contents(&backup), held);

    let copy = NewConversationCopy {
        session: SECOND.into(),
        copied_from: FIRST.into(),
        cwd: Some("/Users/me/app".into()),
        title: Some("Plan the release".into()),
        is_title_custom: false,
        made_title: Some("Plan the release (Branch)".into()),
    };
    assert!(
        store
            .copy_conversation(id, &copy, Timestamp::UNIX_EPOCH)
            .unwrap()
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    let copies = store.conversation_copies(id).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].notes.as_deref(), Some(FIRST));
    assert_eq!(store.conversation_links(id).unwrap()[0].parent, SECOND);
}
