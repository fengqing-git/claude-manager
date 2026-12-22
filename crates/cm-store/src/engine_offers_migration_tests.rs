use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;
use crate::EngineOfferRecord;

const MODELS: &str = include_str!("../migrations/0076_claude_models.sql");
const OFFERS: &str = include_str!("../migrations/0077_engine_offers.sql");

/// 0.1.65 ended at 76, the models each account's Claude Code offers; what the app asked after
/// somebody signed in to Claude Desktop comes next.
#[test]
fn what_the_app_asked_follows_0_1_65() {
    assert_eq!([MODELS, OFFERS].map(version_after), [76, 77]);
}

/// A database of 0.1.65 goes up to the latest version in one step, backed up first; each row it
/// had reads as before, and it ends as a new one does.
#[test]
fn a_database_of_0_1_65_keeps_every_row_and_takes_what_was_put_off() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..version_after(MODELS)]).unwrap();
    assert_eq!(user_version(&conn), 76);
    let account = insert_account(&conn, 1, "Work");
    conn.execute(
        "INSERT INTO claude_models (instance_id, engine, seen) VALUES (?1, 'cli', '{}')",
        [account.to_string()],
    )
    .unwrap();
    let before = contents(&conn);
    assert_eq!(before["claude_models"].1.len(), 1);
    assert!(!before.contains_key("engine_offers"));
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    let put_off = [EngineOfferRecord {
        email: Some("desk@example.com".into()),
        is_declined: true,
    }];
    store.save_engine_offers(account, &put_off).unwrap();
    assert_eq!(store.engine_offers().unwrap()[&account], put_off);

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 76);
    assert_eq!(contents(&backup), before);
}
