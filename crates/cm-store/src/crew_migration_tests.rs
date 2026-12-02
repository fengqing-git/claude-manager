use pretty_assertions::assert_eq;

use super::*;

/// Every migration before `0064_crew.sql` (there is no 0035, and two 0049).
const BEFORE: usize = 63;

/// The new tables start empty beside the old ones, which stay whole: the daemon converts them.
#[test]
fn the_old_teams_stay_for_the_daemon_to_convert() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    conn.execute_batch(
        "INSERT INTO teams (id, name, folders, created_at, updated_at) \
           VALUES ('gaaaaa', 'Editor', '[\"/repo\"]', 1, 1);
         INSERT INTO team_goals (id, team_id, title, folder, state, created_at, updated_at) \
           VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
         INSERT INTO team_jobs (id, leader_id, helper_name, title, state, timeout_minutes, \
           created_at, updated_at, number, rank, team_id, role_id, goal_id) \
           VALUES ('taaaa', 'leader', 'Codex', 'Do it', 'queued', 60, 1, 1, 1, 1, 'gaaaaa', \
           'coding', 'oaaaaa');",
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert!(!store.is_crew_converted().unwrap());
    assert!(store.crew_projects().unwrap().is_empty());
    let count = |table: &str| -> u32 {
        store
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!(
        [count("teams"), count("team_goals"), count("team_jobs")],
        [1, 1, 1]
    );
}
