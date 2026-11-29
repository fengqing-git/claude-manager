use super::*;

/// The schema before `0050_remote_notifications.sql`, which runs 50th (`docs/data-model.md`).
const BEFORE: usize = 49;

fn has_column(conn: &Connection, column: &str) -> bool {
    conn.prepare("SELECT 1 FROM pragma_table_info('remote_phones') WHERE name = ?1")
        .unwrap()
        .exists([column])
        .unwrap()
}

fn insert(conn: &Connection, phone: &str, needs_you: bool) {
    conn.execute(
        "INSERT INTO remote_phones (phone, device_id, name, platform, app_version, paired_at, \
         last_seen_at, can_answer, can_full_access, notify_needs_you, notify_finished, language) \
         VALUES (?1, '10000000-0000-4000-8000-000000000001', 'Pixel', 'android', '1.0.3', 0, 0, \
         1, 0, ?2, 1, 'zh-Hant-TW')",
        rusqlite::params![phone, needs_you],
    )
    .unwrap();
}

#[test]
fn phones_from_before_keep_what_their_notifications_were_and_then_keep_them_whole() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    assert!(
        !has_column(&conn, "notify_failed"),
        "the migration is the next one"
    );
    let (quiet, told) = (
        "00000000-0000-4000-8000-000000000001",
        "00000000-0000-4000-8000-000000000002",
    );
    insert(&conn, quiet, false);
    insert(&conn, told, true);
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let phones = store.remote_phones().unwrap();
    let of = |id: &str| {
        phones
            .iter()
            .find(|phone| phone.phone == id)
            .unwrap()
            .clone()
    };
    assert!(!of(quiet).notify_failed, "failures went with needs-you");
    assert!(of(told).notify_failed);
    assert!(!of(told).notify_detailed, "no detail until the phone says");
    assert_eq!(of(told).language.as_deref(), Some("zh-Hant-TW"));

    let mut whole = of(told);
    whole.notify_needs_you = false;
    whole.notify_failed = true;
    whole.notify_detailed = true;
    store.save_remote_phone(&whole).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let again = store.remote_phones().unwrap();
    assert_eq!(again.iter().find(|phone| phone.phone == told), Some(&whole));
}
