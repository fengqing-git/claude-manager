use cm_model::InstanceId;

use super::*;

#[test]
fn every_existing_account_gets_the_fullscreen_interface_once() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    // Every migration before 0041 (there is no 0035).
    migrate(&mut conn, Some(&path), &MIGRATIONS[..39]).unwrap();
    let accounts: Vec<(InstanceId, &str)> = [
        "[]",
        r#"["skip-permissions", "chrome"]"#,
        r#"["fullscreen"]"#,
        r#"["later"]"#,
    ]
    .into_iter()
    .map(|options| (InstanceId::generate(), options))
    .collect();
    for (slot, (id, options)) in (1_i64..).zip(&accounts) {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
             memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
             sync_host_sessions, hardware, lan_access, claude_options) \
             VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, ?2, 0, 0, 0, \
             ?4, 0, ?5)",
            rusqlite::params![
                id.to_string(),
                slot,
                format!("Work{slot}"),
                crate::hardware::encode(&crate::fixture_hardware()),
                options
            ],
        )
        .unwrap();
        crate::browser::insert(&conn, *id).unwrap();
    }
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let options = |index: usize| {
        store
            .instance(accounts[index].0)
            .unwrap()
            .unwrap()
            .claude_options
    };
    assert_eq!(options(0), ["fullscreen"]);
    assert_eq!(options(1), ["chrome", "fullscreen", "skip-permissions"]);
    assert_eq!(options(2), ["fullscreen"], "never twice");
    assert_eq!(options(3), ["fullscreen", "later"]);
}
