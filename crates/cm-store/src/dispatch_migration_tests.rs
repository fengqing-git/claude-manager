use pretty_assertions::assert_eq;

use super::*;
use crate::TeamDispatchRecord;

/// Every migration before `0060_team_dispatch.sql` (there is no 0035, and two 0049).
const BEFORE: usize = 59;

/// A team from before dispatch gets the owner's defaults, its roles their presets' kinds (no
/// stored kinds), and a high-risk mark stays high.
#[test]
fn teams_from_before_dispatch_get_the_owners_defaults() {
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
    for (id, position) in [("lead", 0), ("coding", 1)] {
        conn.execute(
            "INSERT INTO team_roles (team_id, id, preset, avatar, position) \
             VALUES ('gaaaaa', ?1, ?1, '{}', ?2)",
            rusqlite::params![id, position],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO team_jobs (id, leader_id, title, state, timeout_minutes, created_at, \
         updated_at, number, rank, team_id, role_id) VALUES ('t0001', \
         '0192f7a0-0001-7000-8000-000000000001', 'T', 'queued', 240, 0, 0, 1, 0, 'gaaaaa', \
         'coding')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO team_job_risks (job_id, risk) VALUES ('t0001', 'high')",
        [],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let team = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(team.dispatch, TeamDispatchRecord::default());
    assert!(team.roles.iter().all(|role| role.kinds.is_none()));
    assert_eq!(store.team_high_risk_jobs().unwrap(), ["t0001"]);
    assert_eq!(
        store.team_job_risk_levels().unwrap(),
        [("t0001".to_owned(), "high".to_owned())]
    );
    assert!(store.team_worker_profiles().unwrap().is_empty());
    assert!(store.team_job_dispatches().unwrap().is_empty());
    assert!(
        store
            .team_suggestions("gaaaaa", jiff::Timestamp::UNIX_EPOCH)
            .unwrap()
            .is_empty()
    );
}
