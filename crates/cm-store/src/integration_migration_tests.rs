use pretty_assertions::assert_eq;

use super::*;

/// Every migration before `0061_team_integration.sql` (there is no 0035, and two 0049).
const BEFORE: usize = 60;

/// A team's old check commands become the check `default` of each project's list (only real
/// commands); history and notifications are kept and take the new kinds.
#[test]
fn old_check_commands_become_the_default_check_and_history_takes_new_kinds() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    conn.execute(
        "INSERT INTO teams (id, name, folders, created_at, updated_at) \
         VALUES ('gaaaaa', 'Editor', '[]', 0, 0)",
        [],
    )
    .unwrap();
    for (folder, command, minutes) in [
        ("/repo/a", Some(" just test "), 15),
        ("/repo/b", None, 10),
        ("/repo/c", Some("   "), 10),
    ] {
        conn.execute(
            "INSERT INTO team_checks (team_id, folder, check_command, check_timeout_minutes) \
             VALUES ('gaaaaa', ?1, ?2, ?3)",
            rusqlite::params![folder, command, minutes],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO team_job_history (job_id, kind, body, created_at) \
         VALUES ('t0001', 'check', '{}', 1)",
        [],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let lists = store.team_check_def_lists("gaaaaa").unwrap();
    assert_eq!(lists.keys().collect::<Vec<_>>(), ["/repo/a"]);
    let default = &lists["/repo/a"][0];
    assert_eq!(default.id, crate::DEFAULT_CHECK_DEF);
    assert_eq!(default.command, "just test");
    assert_eq!(default.timeout_minutes, 15);
    assert!(default.on_task && !default.on_merge && !default.on_final);
    assert_eq!(default.name, None);
    assert_eq!(default.platform, None);
    // The old command is untouched, for older daemons.
    assert_eq!(
        store
            .teams_check("gaaaaa", "/repo/a")
            .unwrap()
            .unwrap()
            .check_command,
        Some(" just test ".to_owned())
    );
    assert!(store.team_integrations("gaaaaa").unwrap().is_empty());
    assert!(store.all_team_job_links().unwrap().is_empty());

    let kinds: Vec<String> = {
        let mut statement = store
            .conn
            .prepare("SELECT kind FROM team_job_history ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(kinds, ["check"]);
    for kind in ["cross_review", "escalated", "merge"] {
        store
            .add_team_history("t0001", kind, "{}", jiff::Timestamp::UNIX_EPOCH)
            .unwrap();
    }
    assert!(
        store
            .add_team_history("t0001", "merged", "{}", jiff::Timestamp::UNIX_EPOCH)
            .is_err()
    );

    // Integration news is kept beside the task's state, which never replaces it.
    let main = crate::teams::tests::account(&mut store, "Main");
    let at = jiff::Timestamp::UNIX_EPOCH;
    store
        .add_team_notification("t0001", main, "integration", "merged", at, 10)
        .unwrap();
    store
        .add_team_notification("t0001", main, "finished", "done", at, 10)
        .unwrap();
    store.delete_team_state_notifications("t0001").unwrap();
    let kinds: Vec<String> = store
        .list_team_notifications()
        .unwrap()
        .into_iter()
        .map(|note| note.kind)
        .collect();
    assert_eq!(kinds, ["integration"]);
    assert!(
        store
            .add_team_notification("t0001", main, "merge", "x", at, 10)
            .is_err()
    );
}
