use super::*;

/// The schema before `0052_remote_accounts.sql`, which runs 52nd (`docs/data-model.md`).
const BEFORE: usize = 51;

#[test]
fn phones_from_before_may_not_start_or_stop_accounts_nor_hear_of_their_usage() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    let has = |table: &str| {
        conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .unwrap()
            .exists([table])
            .unwrap()
    };
    assert!(!has("remote_quota_alerts"), "the migration is the next one");
    conn.execute(
        "INSERT INTO remote_phones (phone, device_id, name, platform, app_version, paired_at, \
         last_seen_at, can_answer, can_full_access) VALUES \
         ('00000000-0000-4000-8000-000000000001', '10000000-0000-4000-8000-000000000001', \
         'Pixel', 'android', '1.0.3', 0, 0, 1, 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let phones = store.remote_phones().unwrap();
    assert!(
        !phones[0].can_start_stop,
        "off until the person turns it on"
    );
    assert!(!phones[0].notify_quota_reached && !phones[0].notify_quota_restored);
    assert!(phones[0].can_full_access, "the other switches stay");

    let mut told = phones[0].clone();
    told.can_start_stop = true;
    told.notify_quota_reached = true;
    store.save_remote_phone(&told).unwrap();
    assert_eq!(store.remote_phones().unwrap(), vec![told]);
    assert!(store.quota_alerts().unwrap().is_empty());
}
