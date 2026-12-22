use std::collections::BTreeMap;

use pretty_assertions::assert_eq;
use rusqlite::types::Value;

use super::*;
use crate::CrewPathKind;

/// The version a database is at once `sql` ran: its place in the list, counted from 1.
pub(super) fn version_after(sql: &'static str) -> usize {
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

const PLUGIN: &str = r#"{"id":"p1","slug":"tidy","name":"Tidy"}"#;

/// What a database of 0.1.60 may hold, a plugin's doings among it.
fn rows() -> String {
    format!(
        "INSERT INTO preferences VALUES ('marker', '1');
         INSERT INTO crew_projects (id, folders, ask_before_landing, created_at, updated_at) \
           VALUES ('gaaaaa', '[\"/repo\"]', 0, 1, 1);
         INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
           VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
         INSERT INTO crew_tasks (id, goal_id, project_id, title, member_name, worker, \
           worker_name, state, rank, workspace, created_at, since) VALUES ('taaaaa', 'oaaaaa', \
           'gaaaaa', 'Do it', 'Back', 'agent:codex', 'Codex', 'stopped', 1, 'own', 1, 1);
         INSERT INTO crew_task_paths (task_id, path) VALUES ('taaaaa', 'src/b.rs'), \
           ('taaaaa', 'src/a.rs');
         INSERT INTO crew_task_history (task_id, at, speaker, what, text, plugin) VALUES \
           ('taaaaa', 1, NULL, 'created', NULL, NULL), \
           ('taaaaa', 2, 'plugin', 'stopped', NULL, '{PLUGIN}');
         INSERT INTO crew_messages (id, task_id, speaker, text, at) VALUES \
           ('s1', 'taaaaa', 'lead', 'Go on', 3), ('s2', 'taaaaa', 'plugin', 'Hi', 4);
         INSERT INTO crew_asks (id, goal_id, kind, body, state, answer, answered_by, created_at, \
           answered_at, plugin) VALUES ('k0001', 'oaaaaa', 'question', '{{\"text\":\"A?\"}}', \
           'answered', 'Yes', 'plugin', 1, 2, '{PLUGIN}');
         INSERT INTO crew_pause (id, since, plugin) VALUES (1, 5, '{PLUGIN}');"
    )
}

/// Every row of each table, by the columns it has, in the order of those columns' values.
pub(super) fn contents(conn: &Connection) -> BTreeMap<String, (Vec<String>, Vec<Vec<Value>>)> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let columns: Vec<String> = conn
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let rows = rows_by(conn, &table, &columns);
            (table, (columns, rows))
        })
        .collect()
}

pub(super) fn rows_by(conn: &Connection, table: &str, columns: &[String]) -> Vec<Vec<Value>> {
    let named: Vec<String> = columns
        .iter()
        .map(|column| format!("\"{column}\""))
        .collect();
    let order: Vec<String> = (1..=columns.len()).map(|at| at.to_string()).collect();
    let sql = format!(
        "SELECT {} FROM \"{table}\" ORDER BY {}",
        named.join(", "),
        order.join(", ")
    );
    conn.prepare(&sql)
        .unwrap()
        .query_map([], |row| {
            (0..columns.len())
                .map(|at| row.get::<_, Value>(at))
                .collect()
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

pub(super) fn schema(conn: &Connection) -> Vec<(String, String, Option<String>)> {
    conn.prepare(
        "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .unwrap()
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

pub(super) fn user_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

/// 0.1.60 ended at 71; the granted sessions' record comes next, then the board's two.
#[test]
fn the_grants_and_the_board_follow_0_1_60_in_this_order() {
    assert_eq!(through_crew_plugins(), 71);
    let after = [
        include_str!("../migrations/0072_plugin_grants.sql"),
        include_str!("../migrations/0073_crew_board.sql"),
        include_str!("../migrations/0074_crew_verify.sql"),
    ]
    .map(version_after);
    assert_eq!(after, [72, 73, 74]);
}

/// A database of 0.1.60 goes up to the latest version in one step, backed up first; each row it
/// had reads as before, a task's changed files become those of kind `changed`, and it ends as a
/// new one does.
#[test]
fn a_database_of_0_1_60_keeps_every_row_through_the_grants_and_the_board() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(
        &mut conn,
        Some(&path),
        &MIGRATIONS[..through_crew_plugins()],
    )
    .unwrap();
    conn.execute_batch(&rows()).unwrap();
    assert_eq!(user_version(&conn), 71);
    let before = contents(&conn);
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    assert_eq!(
        before["crew_task_paths"].1.len() + before["crew_messages"].1.len(),
        4,
        "the rows were there to keep"
    );

    assert_eq!(
        store.crew_task_paths("taaaaa").unwrap(),
        ["src/a.rs", "src/b.rs"]
    );
    assert!(
        store
            .crew_task_paths_of("taaaaa", CrewPathKind::Claimed)
            .unwrap()
            .is_empty()
    );
    let task = store.crew_task("taaaaa").unwrap().unwrap();
    assert_eq!(task.verification, None, "tasks of before are not verified");
    assert!(store.plugin_grants(10).unwrap().is_empty());
    let new_rows: i64 = store
        .conn
        .query_row(
            "SELECT (SELECT count(*) FROM crew_threads) + (SELECT count(*) FROM crew_posts) \
             + (SELECT count(*) FROM crew_post_deliveries)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(new_rows, 0);

    let fresh = Store::open_in_memory().unwrap();
    assert_eq!(schema(&store.conn), schema(&fresh.conn));

    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 71);
    assert_eq!(contents(&backup), before);
}
