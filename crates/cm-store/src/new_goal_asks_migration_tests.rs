use pretty_assertions::assert_eq;

use super::*;

/// Every migration up to `0067_crew_ops.sql`; `0068_crew_new_goal_asks.sql` comes after it,
/// whatever else does.
fn through_crew_ops() -> usize {
    let crew_ops = M::up(include_str!("../migrations/0067_crew_ops.sql"));
    MIGRATIONS
        .iter()
        .position(|migration| *migration == crew_ops)
        .expect("0067 is a migration")
        + 1
}

fn kinds(conn: &Connection) -> Vec<(String, String)> {
    let mut statement = conn
        .prepare("SELECT id, kind FROM crew_asks ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The asks there were keep their kinds; a lead's new goal is one more, and nothing else is.
#[test]
fn asks_keep_their_kinds_and_new_goals_are_one_more() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..through_crew_ops()]).unwrap();
    conn.execute_batch(
        "INSERT INTO crew_projects (id, folders, ask_before_landing, created_at, updated_at) \
           VALUES ('gaaaaa', '[\"/repo\"]', 0, 1, 1);
         INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
           VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
         INSERT INTO crew_asks (id, goal_id, task_id, kind, body, state, created_at) VALUES \
           ('k0001', 'oaaaaa', NULL, 'question', '{\"text\":\"A?\"}', 'open', 1), \
           ('k0002', 'oaaaaa', 'taaaa', 'report', '{\"text\":\"B\"}', 'open', 2), \
           ('k0003', 'oaaaaa', 'taaaa', 'command', '{\"command\":\"ls\"}', 'answered', 3);",
    )
    .unwrap();
    let new_goal = "INSERT INTO crew_asks (id, goal_id, kind, body, state, created_at) \
                    VALUES ('k0004', 'oaaaaa', 'new_goal', '{\"text\":\"Ship\"}', 'open', 4)";
    assert!(conn.execute(new_goal, []).is_err(), "not a kind before");
    drop(conn);

    let store = Store::open(&path).unwrap();
    let before = vec![
        ("k0001".to_owned(), "question".to_owned()),
        ("k0002".to_owned(), "report".to_owned()),
        ("k0003".to_owned(), "command".to_owned()),
    ];
    assert_eq!(kinds(&store.conn), before);
    let open: Vec<String> = store
        .open_crew_asks()
        .unwrap()
        .into_iter()
        .map(|ask| ask.kind)
        .collect();
    assert_eq!(open, ["question", "report"]);
    store.conn.execute(new_goal, []).unwrap();
    let other = "INSERT INTO crew_asks (id, goal_id, kind, body, state, created_at) \
                 VALUES ('k0005', 'oaaaaa', 'other', '{}', 'open', 5)";
    assert!(store.conn.execute(other, []).is_err(), "still checked");
    assert_eq!(kinds(&store.conn).len(), 4);
}
