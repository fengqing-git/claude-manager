use cm_model::ProxyId;
use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;
use crate::Region;

const FRONTS: &str = include_str!("../migrations/0078_proxy_fronts.sql");
const REGION: &str = include_str!("../migrations/0079_proxy_region.sql");

/// Nobody said anything of the accounts an older database holds, so none of them is settled;
/// nothing else about them changes.
#[test]
fn accounts_from_before_are_undecided() {
    let before = version_after(REGION) - 1;
    assert!(version_after(FRONTS) <= before, "the released ones first");
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..before]).unwrap();
    let proxy = ProxyId::generate().to_string();
    conn.execute(
        "INSERT INTO proxies (id, name, host, port, has_credentials, created_at, updated_at) \
         VALUES (?1, 'tokyo', 'proxy.example.com', 1080, 0, 0, 0)",
        [&proxy],
    )
    .unwrap();
    let accounts = [("Work", 1), ("Home", 2)].map(|(name, slot)| insert_account(&conn, slot, name));
    conn.execute(
        "UPDATE instances SET proxy_id = ?1, timezone = 'Asia/Tokyo' WHERE slot = 1",
        [&proxy],
    )
    .unwrap();
    let rows = contents(&conn);
    assert_eq!(rows["instances"].1.len(), accounts.len());
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &rows {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    let regions = store.regions().unwrap();
    assert_eq!(regions.len(), accounts.len());
    for ((instance, region), id) in regions.iter().zip(accounts) {
        assert_eq!(instance.id, id);
        assert_eq!(region, &Region::default());
        assert_eq!(instance.follow_proxy_region, None);
        assert!(!instance.is_timezone_settled);
    }

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), before as i64);
    assert_eq!(contents(&backup), rows);
}
