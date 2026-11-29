use cm_model::InstanceId;

use super::*;

/// The schema before `0055_team_user_messages.sql`, which runs 55th (`docs/data-model.md`).
const BEFORE: usize = 54;

#[test]
fn waiting_notifications_stay_and_the_users_words_to_a_helper_are_kept_like_messages() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    let main = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options) \
         VALUES (?1, 1, 'Main', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, 1, ?2, 0, \
         '[]')",
        rusqlite::params![
            main.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    let insert = |kind: &str| {
        conn.execute(
            "INSERT INTO team_notifications (job_id, leader_id, kind, text, created_at) \
             VALUES ('t1', ?1, ?2, 'words', 0)",
            rusqlite::params![main.to_string(), kind],
        )
    };
    insert("finished").unwrap();
    assert!(insert("user_message").is_err(), "new with the migration");
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let kinds = |store: &Store| -> Vec<String> {
        store
            .list_team_notifications()
            .unwrap()
            .into_iter()
            .map(|record| record.kind)
            .collect()
    };
    assert_eq!(kinds(&store), ["finished"], "what waited stays");
    let now = jiff::Timestamp::UNIX_EPOCH;
    store
        .add_team_notification("t1", main, "user_message", "use port 9000", now, 50)
        .unwrap();
    assert_eq!(kinds(&store), ["finished", "user_message"]);
    store
        .add_team_notification("t1", main, "paused", "why", now, 50)
        .unwrap();
    assert_eq!(
        kinds(&store),
        ["user_message", "paused"],
        "a state replaces only a state"
    );
    assert_eq!(store.delete_team_state_notifications("t1").unwrap(), 1);
    assert_eq!(kinds(&store), ["user_message"]);
}
