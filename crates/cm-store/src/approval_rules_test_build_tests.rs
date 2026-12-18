use std::collections::BTreeMap;

use pretty_assertions::assert_eq;

use super::crew_board_migration_tests::{contents, rows_by, schema, user_version};
use super::crew_board_test_builds_tests::{BETWEEN, CREW_ROWS, FIRST, SECOND, made_by, released};
use super::*;
use crate::approval_rules_test_build::ApprovalRulesTestBuild;
use crate::crew_board_test_builds::BoardTestBuild;
use crate::test_builds::TestBuild;

/// The test build's own migration, its 71st after 0.1.59's 70: `0071_crew_approval_rules.sql`,
/// which reads as 0075 does.
const RULES: &str = include_str!("../migrations/0075_crew_approval_rules.sql");
const BUILD: &[&str] = &[RULES];

/// The migrations of 0.1.59, which the test build was made on.
const BEFORE_THE_RULES: usize = 70;
/// Through 0074, the last before the rules in the list.
const THROUGH_THE_BOARD: usize = 74;

/// What the test build holds beside a crew's rows: a task's changed files as 0.1.59 keeps them,
/// and what the rules keep.
const OWN_ROWS: &str = r#"
INSERT INTO crew_task_paths (task_id, path) VALUES ('taaaaa', 'src/b.rs'), ('taaaaa', 'src/a.rs');
INSERT INTO crew_task_allowed (task_id, command, approved_by, at) VALUES
  ('taaaaa', 'cargo test', 'user', 6), ('tbbbbb', 'git status', 'lead', 7);
INSERT INTO crew_goal_allowed (goal_id, command, sha256, approved_by, at) VALUES
  ('oaaaaa', 'bash check.sh', printf('%064d', 1), 'user', 8);
INSERT INTO crew_scripts (id, goal_id, path, sha256, bytes, text, asked_at, approved_at) VALUES
  (1, 'oaaaaa', 'check.sh', printf('%064d', 1), 12, 'echo checked', 7, 8),
  (2, 'oaaaaa', 'check.sh', printf('%064d', 2), 70000, NULL, 9, NULL);
INSERT INTO crew_rules (id, goal_id, kind, value, reason, state, proposed_at, decided_at, hits,
  hit_at) VALUES
  ('raaaaa', 'oaaaaa', 'prefix', 'cargo ', 'Builds and tests', 'active', 9, 10, 3, 11),
  ('rbbbbb', 'oaaaaa', 'read', '/repo/docs', NULL, 'proposed', 12, NULL, 0, NULL);
"#;

const RECOGNIZED: Option<TestBuild> = Some(TestBuild::ApprovalRules(ApprovalRulesTestBuild));

/// What the test build made, with rows in the tables a crew uses and in the rules'.
fn filled_by_the_build(path: &Path) -> Connection {
    let conn = made_by(path, &[BUILD]);
    conn.execute_batch(CREW_ROWS).unwrap();
    conn.execute_batch(OWN_ROWS).unwrap();
    conn
}

fn sha(n: u32) -> String {
    format!("{n:064}")
}

/// The test build left 71 with the rules: 0071 to 0074 run in the four places after it and 0075
/// does not; it ends as a new database, backed up first, each row read as before.
#[test]
fn the_test_build_s_database_upgrades_through_0071_to_0074() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let conn = filled_by_the_build(&path);
    assert_eq!(user_version(&conn), 71);
    assert_eq!(
        TestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
        RECOGNIZED
    );
    assert_eq!(
        BoardTestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
        None
    );
    assert_eq!(
        TestBuild::recognize(&conn, THROUGH_THE_BOARD).unwrap(),
        None,
        "a list without the rules"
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
            "crew_task_paths",
            "crew_task_allowed",
            "crew_goal_allowed",
            "crew_scripts",
            "crew_rules"
        ]
        .map(|table| before[table].1.len()),
        [2, 2, 2, 1, 2, 2],
        "the rows were there to keep"
    );
    assert_eq!(
        schema(&store.conn),
        schema(&Store::open_in_memory().unwrap().conn)
    );

    let allowed: Vec<String> = store
        .crew_task_allowed()
        .unwrap()
        .into_iter()
        .map(|allowed| format!("{} {} {}", allowed.task, allowed.by, allowed.command))
        .collect();
    assert_eq!(
        allowed,
        ["taaaaa user cargo test", "tbbbbb lead git status"]
    );
    assert_eq!(
        store
            .crew_goal_script_allowed_by("oaaaaa", "bash check.sh", &sha(1))
            .unwrap()
            .as_deref(),
        Some("user")
    );
    let script = store
        .last_approved_crew_script("oaaaaa", "check.sh")
        .unwrap()
        .unwrap();
    assert_eq!(
        (script.sha256, script.text.as_deref()),
        (sha(1), Some("echo checked"))
    );
    let rules: Vec<(String, u32)> = store
        .open_crew_rules()
        .unwrap()
        .into_iter()
        .map(|rule| (rule.id, rule.hits))
        .collect();
    assert_eq!(rules, [("raaaaa".to_owned(), 3), ("rbbbbb".to_owned(), 0)]);
    assert_eq!(
        store.crew_task_paths("taaaaa").unwrap(),
        ["src/a.rs", "src/b.rs"]
    );
    let task = store.crew_task("tbbbbb").unwrap().unwrap();
    assert_eq!(task.verification, None);
    assert!(store.crew_threads_waiting("oaaaaa").unwrap().is_empty());
    assert!(store.plugin_grants(10).unwrap().is_empty());
    assert_eq!(
        store.crew_pause_by().unwrap().map(|(_, plugin)| plugin),
        Some(None)
    );

    let backup = Connection::open(backup_path(&path, MIGRATIONS.len())).unwrap();
    assert_eq!(user_version(&backup), 71);
    assert_eq!(contents(&backup), before);
}

/// Migrations added after the rules run after what the test build lacked, as for any database.
#[test]
fn a_migration_after_the_rules_runs_after_the_fill_in() {
    let mut next = MIGRATIONS.to_vec();
    next.push(M::up(
        "CREATE TABLE example (id INTEGER PRIMARY KEY) STRICT;",
    ));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = made_by(&path, &[BUILD]);
    migrate(&mut conn, Some(&path), &next).unwrap();
    assert_eq!(user_version(&conn), next.len() as i64);
    let mut fresh = Connection::open_in_memory().unwrap();
    configure(&fresh).unwrap();
    migrate(&mut fresh, None, &next).unwrap();
    assert_eq!(schema(&conn), schema(&fresh));
    assert!(backup_path(&path, next.len()).exists());
}

/// A repaired database is at the list's last: it opens again as it is, without a second backup,
/// and is no test build's any more.
#[test]
fn a_repaired_database_opens_again_as_it_is() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    drop(filled_by_the_build(&path));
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
        TestBuild::recognize(&store.conn, MIGRATIONS.len()).unwrap(),
        None
    );
}

/// Databases of 0.1.60 (71) and of 0.1.61, on the way (72 to 74) and at its last, are no test
/// build's: they upgrade as usual, keeping every row.
#[test]
fn released_databases_are_no_test_builds() {
    for version in 71..=MIGRATIONS.len() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let conn = released(&path, version);
        conn.execute_batch(CREW_ROWS).unwrap();
        assert_eq!(
            TestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
            None,
            "{version}"
        );
        assert_eq!(
            ApprovalRulesTestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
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
        assert_eq!(
            schema(&store.conn),
            schema(&Store::open_in_memory().unwrap().conn),
            "{version}"
        );
    }
}

/// The board's test builds are recognized as before, as the board's and never as the rules'.
#[test]
fn the_board_s_test_builds_stay_the_board_s() {
    let cases: [(&[&[&str]], usize); 4] = [
        (&[FIRST], 71),
        (&[BETWEEN], 71),
        (&[SECOND], 72),
        (&[FIRST, SECOND], 72),
    ];
    for (builds, version) in cases {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.db");
        let conn = made_by(&path, builds);
        let build = TestBuild::recognize(&conn, MIGRATIONS.len()).unwrap();
        assert_eq!(
            build,
            BoardTestBuild::recognize(&conn, MIGRATIONS.len())
                .unwrap()
                .map(TestBuild::Board),
            "{version}"
        );
        assert_eq!(
            build.map(|build| (build.of(), build.version())),
            Some(("the crew board", version))
        );
        assert_eq!(
            ApprovalRulesTestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
            None,
            "{version}"
        );
    }
}

/// What 0.1.60 and the board's test builds do to the test build's database changes nothing: 0.1.60
/// and the board's first are at 71 too, and the second fails at 0074's columns for a board it
/// lacks. It is still the test build's, and upgrades.
#[test]
fn others_at_71_or_72_leave_the_test_build_s_database_to_upgrade() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = filled_by_the_build(&path);
    let before = (user_version(&conn), schema(&conn), contents(&conn));
    let board_build = |own: &[&'static str]| {
        let mut steps = MIGRATIONS[..BEFORE_THE_RULES].to_vec();
        steps.extend(own.iter().map(|sql| M::up(sql)));
        steps
    };
    migrate(&mut conn, Some(&path), &MIGRATIONS[..71]).unwrap();
    migrate(&mut conn, Some(&path), &board_build(FIRST)).unwrap();
    let error = migrate(&mut conn, Some(&path), &board_build(SECOND)).unwrap_err();
    assert!(matches!(error, StoreError::Migration(_)), "{error:?}");
    assert_eq!(
        (user_version(&conn), schema(&conn), contents(&conn)),
        before
    );
    assert_eq!(
        TestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
        RECOGNIZED
    );
    drop(conn);

    let store = Store::open(&path).unwrap();
    assert_eq!(user_version(&store.conn), MIGRATIONS.len() as i64);
    assert_eq!(
        schema(&store.conn),
        schema(&Store::open_in_memory().unwrap().conn)
    );
}

/// A database that only looks like the test build's, short of none of the rules but with
/// something of 0071 to 0074 or at another version, takes the usual upgrade, which fails as
/// before and leaves it as it was. So do the test build's that a build through 0072 or 0074
/// opened after it.
#[test]
fn look_alikes_fail_as_before_and_stay_as_they_were() {
    let the_build = |path: &Path| made_by(path, &[BUILD]);
    fails_as_before("the build's at 70", the_build, "PRAGMA user_version = 70;");
    fails_as_before("the build's at 72", the_build, "PRAGMA user_version = 72;");
    fails_as_before("0.1.60's with the rules", |path| released(path, 71), RULES);
    for through in [72, THROUGH_THE_BOARD] {
        let opened_later = |path: &Path| {
            let mut conn = made_by(path, &[BUILD]);
            migrate(&mut conn, Some(path), &MIGRATIONS[..through]).unwrap();
            conn
        };
        fails_as_before(
            &format!("the build's, then opened through {through}"),
            opened_later,
            "",
        );
    }

    let (tables, columns) = made_by_0071_to_0074();
    assert_eq!(
        tables,
        [
            "crew_board_hours",
            "crew_board_once",
            "crew_post_deliveries",
            "crew_posts",
            "crew_threads",
            "plugin_grant_refusals",
            "plugin_grants"
        ]
    );
    for table in tables {
        fails_as_before(
            &format!("the build's with {table}"),
            the_build,
            &format!("CREATE TABLE {table} (id INTEGER) STRICT;"),
        );
    }
    assert_eq!(
        columns,
        [
            ("crew_asks", "plugin"),
            ("crew_members", "held_by"),
            ("crew_pause", "plugin"),
            ("crew_task_history", "plugin"),
            ("crew_task_paths", "kind"),
            ("crew_tasks", "verification")
        ]
        .map(|(table, column)| (table.to_owned(), column.to_owned()))
    );
    for (table, column) in columns {
        fails_as_before(
            &format!("the build's with {table}.{column}"),
            the_build,
            &format!("ALTER TABLE {table} ADD COLUMN {column} TEXT;"),
        );
    }
}

/// Rules short of a table, the index or a column, or with more than 0075 makes, or made other
/// than 0075 makes them, are no test build's: the repair would skip 0075, and what it makes
/// would never be as it does.
#[test]
fn rules_other_than_0075_makes_are_no_test_build() {
    let the_build = |path: &Path| made_by(path, &[BUILD]);
    let probe = Connection::open_in_memory().unwrap();
    probe.execute_batch(RULES).unwrap();
    let made: Vec<(String, String)> = schema(&probe)
        .into_iter()
        .map(|(kind, name, _)| (kind, name))
        .collect();
    assert_eq!(
        made,
        [
            ("table", "crew_goal_allowed"),
            ("table", "crew_rules"),
            ("index", "crew_rules_goal"),
            ("table", "crew_scripts"),
            ("table", "crew_task_allowed")
        ]
        .map(|(kind, name)| (kind.to_owned(), name.to_owned()))
    );
    for (kind, name) in made {
        fails_as_before(
            &format!("the build's without {name}"),
            the_build,
            &format!("DROP {kind} {name};"),
        );
    }
    fails_as_before(
        "the build's short of crew_rules.hit_at",
        the_build,
        "ALTER TABLE crew_rules DROP COLUMN hit_at;",
    );
    fails_as_before(
        "the build's with crew_rules.extra",
        the_build,
        "ALTER TABLE crew_rules ADD COLUMN extra TEXT;",
    );
    fails_as_before(
        "the build's with an index more",
        the_build,
        "CREATE INDEX crew_rules_state ON crew_rules(state);",
    );
    fails_as_before(
        "the build's with crew_task_allowed other than 0075 makes it",
        the_build,
        "DROP TABLE crew_task_allowed;
         CREATE TABLE crew_task_allowed (
           task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
           command TEXT NOT NULL,
           approved_by TEXT NOT NULL,
           at INTEGER NOT NULL,
           PRIMARY KEY (task_id, command)
         ) STRICT, WITHOUT ROWID;",
    );
}

/// What `make` left, changed by `then`, is no test build's: the usual upgrade fails and leaves it
/// as it was.
fn fails_as_before(case: &str, make: impl FnOnce(&Path) -> Connection, then: &str) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let conn = make(&path);
    conn.execute_batch(then).unwrap();
    conn.execute_batch(CREW_ROWS).unwrap();
    assert_eq!(
        TestBuild::recognize(&conn, MIGRATIONS.len()).unwrap(),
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

/// The tables 0071 to 0074 make and the columns they give tables of 0.1.59, by name.
fn made_by_0071_to_0074() -> (Vec<String>, Vec<(String, String)>) {
    let columns_at = |version: usize| -> BTreeMap<String, Vec<String>> {
        let mut conn = Connection::open_in_memory().unwrap();
        configure(&conn).unwrap();
        migrate(&mut conn, None, &MIGRATIONS[..version]).unwrap();
        contents(&conn)
            .into_iter()
            .map(|(table, (columns, _))| (table, columns))
            .collect()
    };
    let before = columns_at(BEFORE_THE_RULES);
    let mut tables = Vec::new();
    let mut columns = Vec::new();
    for (table, now) in columns_at(THROUGH_THE_BOARD) {
        match before.get(&table) {
            None => tables.push(table),
            Some(then) => columns.extend(
                now.into_iter()
                    .filter(|column| !then.contains(column))
                    .map(|column| (table.clone(), column)),
            ),
        }
    }
    (tables, columns)
}

/// The fill-in runs in the one transaction of the upgrade: when 0072 or 0073 fails, or one after
/// the rules does, nothing of it stays, and the error says what the database was.
#[test]
fn a_failed_upgrade_of_the_test_build_changes_nothing() {
    fails_whole(
        "0072 fails",
        "CREATE TABLE plugin_grants_by_time (id INTEGER) STRICT;",
        MIGRATIONS,
    );
    fails_whole(
        "0073 fails",
        "CREATE TABLE crew_posts_timed (id INTEGER) STRICT;",
        MIGRATIONS,
    );
    let mut failing_after = MIGRATIONS.to_vec();
    failing_after.push(M::up("CREATE TABLE crew_rules (id TEXT) STRICT;"));
    fails_whole("a later migration fails", "", &failing_after);
}

/// What the test build made, with `stray` in the way of `steps`, fails to upgrade as its database
/// and stays as it was, its backup taken.
fn fails_whole(case: &str, stray: &str, steps: &[M<'static>]) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = filled_by_the_build(&path);
    conn.execute_batch(stray).unwrap();
    assert_eq!(
        TestBuild::recognize(&conn, steps.len()).unwrap(),
        RECOGNIZED,
        "{case}"
    );
    let before = (user_version(&conn), schema(&conn), contents(&conn));

    let error = migrate(&mut conn, Some(&path), steps).unwrap_err();
    assert!(
        matches!(
            error,
            StoreError::TestBuild {
                of: "the crew's approval rules",
                version: 71,
                ..
            }
        ),
        "{case}: {error:?}"
    );
    assert_eq!(
        error.to_string(),
        "could not upgrade the database a test build of the crew's approval rules left at \
         schema 71",
        "{case}"
    );
    assert_eq!(
        (user_version(&conn), schema(&conn), contents(&conn)),
        before,
        "{case}"
    );
    assert!(backup_path(&path, steps.len()).exists(), "{case}");
}
