use pretty_assertions::assert_eq;

use super::*;

/// Every migration before `0062_team_outcomes.sql` (there is no 0035, and two 0049).
const BEFORE: usize = 61;

/// Teams made before phase 3 have no budgets, and the new tables start empty.
#[test]
fn teams_start_without_budgets_records_or_matrices() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    conn.execute(
        "INSERT INTO teams (id, name, folders, created_at, updated_at, max_running) \
         VALUES ('gaaaaa', 'Editor', '[]', 0, 0, 4)",
        [],
    )
    .unwrap();
    drop(conn);

    let store = Store::open(&path).unwrap();
    let team = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(team.dispatch.max_running, Some(4));
    assert_eq!(team.dispatch.daily_run_hours, None);
    assert_eq!(team.dispatch.goal_max_tasks, None);
    assert!(store.team_outcomes().unwrap().is_empty());
    assert!(store.team_goal_matrices("gaaaaa").unwrap().is_empty());
}

/// The schema refuses budgets out of range, unknown platforms and an outcome row naming both
/// an account and an agent.
#[test]
fn the_schema_holds_the_limits() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(&directory.path().join("state.db")).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO teams (id, name, folders, created_at, updated_at) \
             VALUES ('gaaaaa', 'Editor', '[]', 0, 0)",
            [],
        )
        .unwrap();
    for (column, value) in [
        ("daily_run_hours", 0),
        ("daily_run_hours", 1001),
        ("goal_max_tasks", 0),
        ("goal_max_tasks", 2001),
    ] {
        assert!(
            store
                .conn
                .execute(
                    &format!("UPDATE teams SET {column} = ?1 WHERE id = 'gaaaaa'"),
                    [value],
                )
                .is_err(),
            "{column} = {value}"
        );
    }
    store
        .conn
        .execute(
            "INSERT INTO team_goals (id, team_id, title, folder, state, created_at, updated_at) \
             VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 0, 0)",
            [],
        )
        .unwrap();
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO team_goal_matrix (goal_id, platform, check_id, position, set_by, \
                 updated_at) VALUES ('oaaaaa', 'freebsd', 'unit', 0, 'user', 0)",
                [],
            )
            .is_err()
    );
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO team_goal_matrix (goal_id, platform, check_id, position, set_by, \
                 updated_at) VALUES ('oaaaaa', 'mac', 'unit', 16, 'user', 0)",
                [],
            )
            .is_err(),
        "at most 16 cells"
    );
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO team_outcomes (instance_id, agent_id, class, kind, tasks, accepted, \
                 first_pass, rounds, seconds, count, decayed_at, updated_at) \
                 VALUES (NULL, NULL, 'codex', 'algorithm', 0, 0, 0, 0, 0, 0, 0, 0)",
                [],
            )
            .is_err()
    );
}
