use pretty_assertions::assert_eq;

use super::*;

/// Every migration up to `0068_crew_new_goal_asks.sql`; `0069_remote_terminal.sql` comes after
/// it, whatever else does.
fn through_new_goal_asks() -> usize {
    let new_goal_asks = M::up(include_str!("../migrations/0068_crew_new_goal_asks.sql"));
    MIGRATIONS
        .iter()
        .position(|migration| *migration == new_goal_asks)
        .expect("0068 is a migration")
        + 1
}

#[test]
fn phones_from_before_may_not_use_a_terminal_and_asked_for_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(
        &mut conn,
        Some(&path),
        &MIGRATIONS[..through_new_goal_asks()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO remote_phones (phone, device_id, name, platform, app_version, paired_at, \
         last_seen_at, can_answer, can_full_access) VALUES \
         ('00000000-0000-4000-8000-000000000001', '10000000-0000-4000-8000-000000000001', \
         'Pixel', 'android', '1.0.3', 0, 0, 1, 1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO remote_audit (at, phone, action, outcome) VALUES (0, NULL, 'paired', \
         'succeeded')",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    let phones = store.remote_phones().unwrap();
    assert!(!phones[0].can_terminal, "off until the person turns it on");
    assert!(phones[0].features.is_empty());
    assert!(phones[0].can_full_access, "the other switches stay");
    let log = store.remote_audit(&["paired"], 10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].amount, None);
}
