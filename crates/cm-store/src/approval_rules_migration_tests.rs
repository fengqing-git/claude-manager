use pretty_assertions::assert_eq;

use super::*;

/// The version a database is at once `sql` ran: its place in the list, counted from 1.
fn version_after(sql: &'static str) -> usize {
    let wanted = M::up(sql);
    MIGRATIONS
        .iter()
        .position(|migration| *migration == wanted)
        .expect("a migration of the list")
        + 1
}

/// The last migration of 0.1.60.
fn through_crew_plugins() -> usize {
    version_after(include_str!("../migrations/0071_crew_plugins.sql"))
}

/// The last migration before the board's.
fn through_plugin_grants() -> usize {
    version_after(include_str!("../migrations/0072_plugin_grants.sql"))
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

fn user_version(conn: &Connection) -> usize {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    usize::try_from(version).unwrap()
}

fn schema(conn: &Connection) -> Vec<(String, String, Option<String>)> {
    conn.prepare(
        "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .unwrap()
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// The approval rules come after the board's two, as the last migration.
#[test]
fn the_approval_rules_follow_the_board() {
    let rules = version_after(include_str!("../migrations/0075_crew_approval_rules.sql"));
    assert_eq!(
        version_after(include_str!("../migrations/0074_crew_verify.sql")),
        74
    );
    assert_eq!(rules, 75);
    assert_eq!(rules, MIGRATIONS.len());
}

/// A goal and a task kept before approvals held beyond one question start with none, and what
/// they keep goes with the goal: from a database of 0.1.60 and from one that has the plugins'
/// grants but not the board.
#[test]
fn goals_kept_before_start_with_nothing_approved_and_no_rules() {
    for from in [through_crew_plugins(), through_plugin_grants()] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let mut conn = Connection::open(&path).unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, Some(&path), &MIGRATIONS[..from]).unwrap();
        conn.execute_batch(
            "INSERT INTO crew_projects (id, folders, created_at, updated_at) \
               VALUES ('gaaaaa', '[]', 1, 1);
             INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, \
               updated_at) VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
             INSERT INTO crew_tasks (id, goal_id, project_id, title, member_name, worker, \
               worker_name, state, rank, workspace, created_at, since) VALUES ('taaaaa', \
               'oaaaaa', 'gaaaaa', 'Do it', 'Back', 'agent:codex', 'Codex', 'stopped', 1, \
               'own', 1, 1);",
        )
        .unwrap();
        assert_eq!(user_version(&conn), from);
        drop(conn);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(user_version(&store.conn), MIGRATIONS.len(), "from {from}");
        assert!(backup_path(&path, MIGRATIONS.len()).exists(), "from {from}");
        assert_eq!(
            schema(&store.conn),
            schema(&Store::open_in_memory().unwrap().conn),
            "from {from}"
        );
        assert!(store.crew_task("taaaaa").unwrap().is_some());
        for table in [
            "crew_task_allowed",
            "crew_goal_allowed",
            "crew_scripts",
            "crew_rules",
        ] {
            assert_eq!(count(&store, table), 0, "{table} from {from}");
        }
        let at = jiff::Timestamp::from_second(2).unwrap();
        let sha = "a".repeat(64);
        assert!(
            store
                .allow_crew_goal_script("oaaaaa", "bash check.sh", &sha, "someone", at)
                .is_err()
        );
        assert!(
            store
                .allow_crew_goal_script("oaaaaa", "bash check.sh", "short", "user", at)
                .is_err()
        );
        store
            .allow_crew_goal_script("oaaaaa", "bash check.sh", &sha, "user", at)
            .unwrap();
        store
            .add_crew_rule(&crate::CrewRuleRecord {
                id: "raaaaa".into(),
                goal: "oaaaaa".into(),
                kind: "everything".into(),
                value: "rm".into(),
                reason: None,
                state: "active".into(),
                proposed_at: at,
                decided_at: None,
                hits: 0,
                hit_at: None,
            })
            .unwrap_err();
        store
            .conn
            .execute("DELETE FROM crew_goals WHERE id = 'oaaaaa'", [])
            .unwrap();
        assert_eq!(count(&store, "crew_goal_allowed"), 0, "from {from}");
    }
}
