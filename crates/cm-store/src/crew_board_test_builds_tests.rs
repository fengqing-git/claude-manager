use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version};
use super::*;
use crate::crew_board_test_builds::BoardTestBuild;

/// The board's migration as the first test build ran it, before it was fixed in place.
const FIRST_BOARD: &str = include_str!("../tests/fixtures/crew_board_first_test_build.sql");
const BOARD: &str = include_str!("../migrations/0073_crew_board.sql");
const VERIFY: &str = include_str!("../migrations/0074_crew_verify.sql");

/// The test builds' own migrations, numbered after 0.1.59's.
pub(super) const FIRST: &[&str] = &[FIRST_BOARD];
/// A build between the two, after the board was fixed in place.
pub(super) const BETWEEN: &[&str] = &[BOARD];
pub(super) const SECOND: &[&str] = &[BOARD, VERIFY];

/// The migrations of 0.1.59, which the test builds were made on.
const BEFORE_THE_BOARD: usize = 70;

/// What a crew holds before the board.
pub(super) const CREW_ROWS: &str = r#"
INSERT INTO preferences VALUES ('marker', '1');
INSERT INTO host_agents (id, name, kind, program, concurrency, created_at)
  VALUES ('codex', 'Codex', 'codex', '/bin/codex', 1, 1);
INSERT INTO crew_projects (id, folders, ask_before_landing, created_at, updated_at)
  VALUES ('gaaaaa', '["/repo"]', 0, 1, 1);
INSERT INTO crew_members (id, project_id, name, avatar, agent_id, position)
  VALUES ('maaaaa', 'gaaaaa', 'Back', '{}', 'codex', 0);
INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at)
  VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
INSERT INTO crew_tasks (id, goal_id, project_id, title, member_id, member_name, worker,
  worker_name, state, rank, workspace, created_at, since) VALUES
  ('taaaaa', 'oaaaaa', 'gaaaaa', 'Do it', 'maaaaa', 'Back', 'agent:codex', 'Codex', 'working',
    1, 'own', 1, 1),
  ('tbbbbb', 'oaaaaa', 'gaaaaa', 'Check it', 'maaaaa', 'Back', 'agent:codex', 'Codex', 'stopped',
    2, 'own', 2, 2);
INSERT INTO crew_task_history (task_id, at, speaker, what, text) VALUES
  ('taaaaa', 1, NULL, 'created', NULL), ('taaaaa', 2, 'lead', 'said', 'Go');
INSERT INTO crew_messages (id, task_id, speaker, text, at) VALUES
  ('s1', 'taaaaa', 'lead', 'Go on', 3), ('s2', 'taaaaa', 'you', 'Hi', 4);
INSERT INTO crew_asks (id, goal_id, kind, body, state, answer, answered_by, created_at,
  answered_at) VALUES ('k0001', 'oaaaaa', 'question', '{"text":"A?"}', 'answered', 'Yes', 'user',
  1, 2);
INSERT INTO crew_pause (id, since) VALUES (1, 5);
"#;

/// What the board adds: paths by kind, threads, posts and how far they got.
const BOARD_ROWS: &str = r#"
INSERT INTO crew_task_paths (task_id, kind, path) VALUES
  ('taaaaa', 'changed', 'src/b.rs'), ('taaaaa', 'changed', 'src/a.rs'),
  ('tbbbbb', 'claimed', 'src/a.rs');
INSERT INTO crew_threads (id, goal_id, kind, state, passed_up, is_for_you, member_posts,
  created_at, updated_at) VALUES
  ('h0001', 'oaaaaa', 'question', 'with_lead', 'unanswered', 0, 1, 10, 20),
  ('h0002', 'oaaaaa', 'claim', 'closed', NULL, 0, 1, 11, 21);
INSERT INTO crew_posts (id, thread_id, goal_id, kind, author, author_task, author_member,
  author_name, is_to_all, paths, text, due_left, created_at) VALUES
  ('p0001', 'h0001', 'oaaaaa', 'question', 'task', 'taaaaa', 'maaaaa', 'Back', 0, '[]',
    'Which port?', 600000, 10),
  ('p0002', 'h0002', 'oaaaaa', 'claim', 'task', 'tbbbbb', 'maaaaa', 'Back', 1, '["src/a.rs"]',
    'Mine.', NULL, 11);
INSERT INTO crew_post_deliveries (post_id, recipient, recipient_name, stage, changed_at) VALUES
  ('p0001', 'tbbbbb', 'Back', 'delivered', 12), ('p0001', ':lead', NULL, 'pending', 12),
  ('p0002', 'taaaaa', 'Back', 'read', 13);
INSERT INTO crew_board_once (goal_id, key, at) VALUES ('oaaaaa', 'overlap:taaaaa:tbbbbb', 13);
INSERT INTO crew_board_hours (goal_id, hour, turns, is_told) VALUES ('oaaaaa', 3600000, 2, 0);
"#;

/// What the verifiers add.
const VERIFIER_ROWS: &str = r#"
UPDATE crew_posts SET from_text = 1 WHERE id = 'p0002';
UPDATE crew_tasks SET verification = '{"state":"pending"}' WHERE id = 'tbbbbb';
"#;

/// A database a release left at `version`.
pub(super) fn released(path: &Path, version: usize) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(path), &MIGRATIONS[..version]).unwrap();
    conn
}

/// A database of 0.1.59 that the test builds then upgraded, one after the other.
pub(super) fn made_by(path: &Path, builds: &[&[&'static str]]) -> Connection {
    let mut conn = released(path, BEFORE_THE_BOARD);
    for own in builds {
        let mut steps = MIGRATIONS[..BEFORE_THE_BOARD].to_vec();
        steps.extend(own.iter().map(|sql| M::up(sql)));
        migrate(&mut conn, Some(path), &steps).unwrap();
    }
    conn
}

/// What the test builds made, with rows in the tables they had.
fn filled_by(path: &Path, builds: &[&[&'static str]]) -> Connection {
    let conn = made_by(path, builds);
    conn.execute_batch(CREW_ROWS).unwrap();
    conn.execute_batch(BOARD_ROWS).unwrap();
    if user_version(&conn) == 72 {
        conn.execute_batch(VERIFIER_ROWS).unwrap();
    }
    conn
}

fn without_comments(sql: &str) -> String {
    sql.lines()
        .map(|line| line.split("--").next().unwrap_or_default().trim_end())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The schema is a new database's; with the first build's board, but for the words of the
/// comments in `crew_posts`.
fn assert_schema_as_new(conn: &Connection, first_board: bool) {
    let fresh = Store::open_in_memory().unwrap();
    let mut new = schema(&fresh.conn);
    let mut upgraded = schema(conn);
    if first_board {
        let posts_without_comments = |entries: &mut Vec<(String, String, Option<String>)>| {
            let (_, _, sql) = entries
                .iter_mut()
                .find(|(_, name, _)| name == "crew_posts")
                .unwrap();
            let words = sql.take().unwrap();
            *sql = Some(without_comments(&words));
            words
        };
        assert_ne!(
            posts_without_comments(&mut upgraded),
            posts_without_comments(&mut new),
            "the first build's comments"
        );
    }
    assert_eq!(upgraded, new);
}

/// A test build's database at `version` opens as the list's last, backed up first; each row
/// reads as before and the board's reads find them.
fn upgrades_keeping_every_row(builds: &[&[&'static str]], version: usize, first_board: bool) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let conn = filled_by(&path, builds);
    let has_verifiers = version == 72;
    assert_eq!(user_version(&conn), version as i64);
    assert_eq!(
        BoardTestBuild::recognize(&conn, MIGRATIONS.len())
            .unwrap()
            .map(BoardTestBuild::version),
        Some(version)
    );
    let before = contents(&conn);
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    for (table, (columns, rows)) in &before {
        assert_eq!(&rows_by(&store.conn, table, columns), rows, "{table}");
    }
    assert_eq!(
        [
            "crew_task_history",
            "crew_threads",
            "crew_posts",
            "crew_post_deliveries"
        ]
        .map(|table| before[table].1.len()),
        [2, 2, 2, 3],
        "the rows were there to keep"
    );
    assert_schema_as_new(&store.conn, first_board);

    let waiting: Vec<String> = store
        .crew_threads_waiting("oaaaaa")
        .unwrap()
        .into_iter()
        .map(|thread| thread.id)
        .collect();
    assert_eq!(waiting, ["h0001"]);
    let timed: Vec<String> = store
        .crew_timed_questions()
        .unwrap()
        .into_iter()
        .map(|post| post.id)
        .collect();
    assert_eq!(timed, ["p0001"]);
    let post = store.crew_post("p0002").unwrap().unwrap();
    assert_eq!(post.from_text, has_verifiers);
    let task = store.crew_task("tbbbbb").unwrap().unwrap();
    assert_eq!(task.verification.is_some(), has_verifiers);
    assert_eq!(
        store.crew_task_paths("taaaaa").unwrap(),
        ["src/a.rs", "src/b.rs"]
    );
    assert!(store.plugin_grants(10).unwrap().is_empty());
    assert_eq!(
        store.crew_pause_by().unwrap().map(|(_, plugin)| plugin),
        Some(None)
    );

    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), version as i64);
    assert_eq!(contents(&backup), before);
}

/// The second test build left 72 with the board and the verifiers: 0071 and 0072 run in their
/// places, and it ends as a new database.
#[test]
fn the_second_test_build_s_database_upgrades_through_0071_and_0072() {
    upgrades_keeping_every_row(&[SECOND], 72, false);
}

/// The first left 71 with an older board: 0071 and 0072, the two indexes it lacked, then 0074.
#[test]
fn the_first_test_build_s_database_upgrades_through_what_it_lacked_and_0074() {
    upgrades_keeping_every_row(&[FIRST], 71, true);
}

/// A build between the two left 71 with the board as 0073 has it, both indexes there already.
#[test]
fn a_build_between_the_two_s_database_upgrades_like_the_first_s() {
    upgrades_keeping_every_row(&[BETWEEN], 71, false);
}

/// The second build upgraded the first's database to 72, keeping the older board.
#[test]
fn a_first_build_s_database_the_second_upgraded_gets_the_indexes_too() {
    upgrades_keeping_every_row(&[FIRST, SECOND], 72, true);
}

/// Migrations added after the board run after what a test build lacked, as for any database.
#[test]
fn a_migration_after_the_board_runs_after_the_fill_in() {
    let mut next = MIGRATIONS.to_vec();
    next.push(M::up(
        "CREATE TABLE example (id INTEGER PRIMARY KEY) STRICT;",
    ));
    for build in [FIRST, SECOND] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let mut conn = made_by(&path, &[build]);
        migrate(&mut conn, Some(&path), &next).unwrap();
        assert_eq!(user_version(&conn), next.len() as i64);
        let names: Vec<String> = schema(&conn).into_iter().map(|(_, name, _)| name).collect();
        for name in ["plugin_grants", "crew_threads_waiting", "example"] {
            assert!(names.iter().any(|kept| kept == name), "{name}");
        }
        assert!(backup_path(&path, next.len()).exists());
    }
}

/// A repaired database is at the list's last: it opens again as it is, without a second backup,
/// and is no test build's any more.
#[test]
fn a_repaired_database_opens_again_as_it_is() {
    let cases: [&[&[&str]]; 4] = [&[FIRST], &[BETWEEN], &[SECOND], &[FIRST, SECOND]];
    for builds in cases {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        drop(filled_by(&path, builds));
        let store = Store::open(&path).unwrap();
        let repaired = (
            user_version(&store.conn),
            schema(&store.conn),
            contents(&store.conn),
        );
        drop(store);
        let backup = backup_path(&path, MIGRATIONS.len());
        std::fs::remove_file(&backup).unwrap();

        let store = Store::open(&path).unwrap();
        assert_eq!(
            (
                user_version(&store.conn),
                schema(&store.conn),
                contents(&store.conn)
            ),
            repaired
        );
        assert!(!backup.exists(), "a second backup");
        assert_eq!(
            BoardTestBuild::recognize(&store.conn, MIGRATIONS.len()).unwrap(),
            None
        );
    }
}

/// Databases of 0.1.60 (71) and 0.1.61 (72, 73) upgrade as usual, keeping every row.
#[test]
fn released_databases_are_no_test_builds() {
    for version in [71, 72, 73] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let conn = released(&path, version);
        conn.execute_batch(CREW_ROWS).unwrap();
        assert_eq!(
            BoardTestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
            None,
            "{version}"
        );
        let before = contents(&conn);
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
        for (table, (columns, rows)) in &before {
            assert_eq!(
                &rows_by(&store.conn, table, columns),
                rows,
                "{version} {table}"
            );
        }
        assert_schema_as_new(&store.conn, false);
    }
}

/// Databases that only look like a test build's take the usual upgrade, which fails as before
/// and leaves them as they were.
#[test]
fn look_alikes_fail_as_before_and_stay_as_they_were() {
    let crew_plugins = include_str!("../migrations/0071_crew_plugins.sql");
    let plugin_grants = include_str!("../migrations/0072_plugin_grants.sql");
    fails_as_before("the board at 70", &[], BOARD);
    fails_as_before(
        "the second build's at 73",
        &[SECOND],
        "PRAGMA user_version = 73;",
    );
    fails_as_before(
        "the first build's at 72, without the verifiers",
        &[FIRST],
        "PRAGMA user_version = 72;",
    );
    fails_as_before(
        "the second build's with 0071's columns",
        &[SECOND],
        crew_plugins,
    );
    fails_as_before(
        "the second build's with the grants",
        &[SECOND],
        plugin_grants,
    );
}

/// A board short of a table or a column, as a build in the middle of writing 0073 or 0074 may
/// have left it, is no test build's: what the repair skips would never be made.
#[test]
fn a_board_short_of_anything_is_no_test_build() {
    let mut missing = Vec::new();
    for (end, _) in BOARD.match_indices("CREATE TABLE").skip(1) {
        let first = BOARD[end..].split_whitespace().nth(2).unwrap();
        fails_as_before(
            &format!("0073 short of {first} and what follows it"),
            &[],
            &format!("{}PRAGMA user_version = 71;", &BOARD[..end]),
        );
        missing.push(first);
    }
    assert_eq!(
        missing,
        [
            "crew_posts",
            "crew_post_deliveries",
            "crew_board_once",
            "crew_board_hours",
            "crew_task_paths_by_kind"
        ]
    );
    fails_as_before(
        "the second build's without crew_tasks.verification",
        &[SECOND],
        "ALTER TABLE crew_tasks DROP COLUMN verification;",
    );
}

/// What the test builds made, changed by `then`, is no test build's: the usual upgrade fails and
/// leaves it as it was.
fn fails_as_before(case: &str, builds: &[&[&'static str]], then: &str) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let conn = made_by(&path, builds);
    conn.execute_batch(then).unwrap();
    conn.execute_batch(CREW_ROWS).unwrap();
    assert_eq!(
        BoardTestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
        None,
        "{case}"
    );
    let before = (user_version(&conn), schema(&conn), contents(&conn));
    drop(conn);

    let error = Store::open(&path).unwrap_err();
    assert!(
        matches!(error, StoreError::Migration(_)),
        "{case}: {error:?}"
    );
    let conn = Connection::open(&path).unwrap();
    assert_eq!(
        (user_version(&conn), schema(&conn), contents(&conn)),
        before,
        "{case}"
    );
}

/// The test build's migrations run in the one transaction of the upgrade: when they fail, the
/// indexes with them, or one after them does, nothing of it stays, and the error says what the
/// database was.
#[test]
fn a_failed_upgrade_of_a_test_build_changes_nothing() {
    let a_table_named_as_an_index = "CREATE TABLE crew_posts_timed (id INTEGER) STRICT;";
    fails_whole(
        "the indexes fail",
        FIRST,
        71,
        a_table_named_as_an_index,
        MIGRATIONS,
    );
    let refusals = "CREATE TABLE plugin_grant_refusals (method TEXT) STRICT;";
    fails_whole("0072 fails", SECOND, 72, refusals, MIGRATIONS);
    let mut failing_after = MIGRATIONS.to_vec();
    failing_after.push(M::up("CREATE TABLE crew_threads (id TEXT) STRICT;"));
    fails_whole("a later migration fails", SECOND, 72, "", &failing_after);
}

/// What `build` made at `version`, with `stray` in the way of `steps`, fails to upgrade as a test
/// build's database and stays as it was, its backup taken.
fn fails_whole(
    case: &str,
    build: &[&'static str],
    version: usize,
    stray: &str,
    steps: &[M<'static>],
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = filled_by(&path, &[build]);
    conn.execute_batch(stray).unwrap();
    let before = (user_version(&conn), schema(&conn), contents(&conn));

    let error = migrate(&mut conn, Some(&path), steps).unwrap_err();
    assert!(
        matches!(error, StoreError::TestBuild { version: left, .. } if left == version),
        "{case}: {error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!(
            "could not upgrade the database a test build of the crew board left at schema {version}"
        ),
        "{case}"
    );
    assert_eq!(
        (user_version(&conn), schema(&conn), contents(&conn)),
        before,
        "{case}"
    );
    assert!(backup_path(&path, steps.len()).exists(), "{case}");
}
