use cm_model::ProxyId;
use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version, version_after};
use super::pilot_names_migration_tests::insert_account;
use super::*;

const REGION: &str = include_str!("../migrations/0079_proxy_region.sql");
const LOCATIONS: &str = include_str!("../migrations/0080_disk_locations.sql");

/// 0.1.67 ended at 79, how accounts go with where their proxy exits; where their Linux disks are
/// comes next.
#[test]
fn where_the_disks_are_follows_0_1_67() {
    assert_eq!([REGION, LOCATIONS].map(version_after), [79, 80]);
}

/// A database of 0.1.67 goes up to the latest version in one step, backed up first; each row it
/// had reads as before, every account's disk is in the data folder, and it ends as a new one
/// does.
#[test]
fn a_database_of_0_1_67_keeps_every_row_and_every_disk_in_the_data_folder() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..version_after(REGION)]).unwrap();
    assert_eq!(user_version(&conn), 79);
    let accounts = [
        insert_account(&conn, 1, "Work"),
        insert_account(&conn, 2, "Home"),
    ];
    let [front, exit] = [(); 2].map(|()| ProxyId::generate().to_string());
    for (id, name, front_id) in [(&front, "front", None), (&exit, "exit", Some(&front))] {
        conn.execute(
            "INSERT INTO proxies (id, name, host, port, has_credentials, front_id, created_at, \
             updated_at) VALUES (?1, ?2, 'proxy.example.com', 1080, 0, ?3, 0, 0)",
            rusqlite::params![id, name, front_id],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE instances SET proxy_id = ?1, region_follow = 'both', region_proxy_id = ?1, \
         region_before = 'UTC' WHERE slot = 1",
        [&exit],
    )
    .unwrap();
    conn.execute("INSERT INTO preferences VALUES ('menuBar', 'false')", [])
        .unwrap();
    let before = contents(&conn);
    assert_eq!(before["instances"].1.len(), 2);
    assert!(!before.contains_key("disk_locations"));
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    let instances = store.list_instances().unwrap();
    assert_eq!(
        instances
            .iter()
            .map(|instance| (instance.id, instance.disk_location))
            .collect::<Vec<_>>(),
        accounts.map(|id| (id, None))
    );
    assert_eq!(
        instances
            .iter()
            .map(|instance| instance.is_timezone_settled)
            .collect::<Vec<_>>(),
        [true, false],
        "no account has its time zone confirmed again"
    );
    assert!(store.disk_locations().unwrap().is_empty());
    assert!(store.disk_moves().unwrap().is_empty());
    let preferences = store.load_preferences().unwrap();
    assert!(!preferences.menu_bar);
    assert_eq!(preferences.new_account_disk_location, None);

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));
    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 79);
    assert_eq!(contents(&backup), before);
}
