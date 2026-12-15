use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::*;
use crate::CrewHistoryRecord;

/// Every migration up to `0070_crew_pilot_names.sql`; `0071_crew_plugins.sql` comes after it.
fn through_pilot_names() -> usize {
    let pilot_names = M::up(include_str!("../migrations/0070_crew_pilot_names.sql"));
    MIGRATIONS
        .iter()
        .position(|migration| *migration == pilot_names)
        .expect("0070 is a migration")
        + 1
}

const ROWS: &str = "INSERT INTO crew_projects (id, folders, ask_before_landing, created_at, \
       updated_at) VALUES ('gaaaaa', '[\"/repo\"]', 0, 1, 1);
     INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
       VALUES ('oaaaaa', 'gaaaaa', 'Ship', '/repo', 'idle', 1, 1);
     INSERT INTO crew_tasks (id, goal_id, project_id, title, member_name, worker, worker_name, \
       state, rank, workspace, created_at, since) VALUES ('taaaaa', 'oaaaaa', 'gaaaaa', 'Do it', \
       'Back', 'agent:codex', 'Codex', 'stopped', 1, 'own', 1, 1);
     INSERT INTO crew_task_history (task_id, at, speaker, what, text) VALUES \
       ('taaaaa', 1, NULL, 'created', NULL), ('taaaaa', 2, 'you', 'stopped', NULL);
     INSERT INTO crew_messages (id, task_id, speaker, text, at) VALUES \
       ('s1', 'taaaaa', 'lead', 'Go on', 3);
     INSERT INTO crew_asks (id, goal_id, kind, body, state, answer, answered_by, created_at, \
       answered_at) VALUES ('k0001', 'oaaaaa', 'question', '{\"text\":\"A?\"}', 'answered', \
       'Yes', 'user', 1, 2);
     INSERT INTO crew_pause (id, since) VALUES (1, 5);";

/// What there was reads as before, every new column empty: the person and 駕駛員 stay who they
/// were.
#[test]
fn what_the_person_and_the_pilot_did_stays_theirs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..through_pilot_names()]).unwrap();
    conn.execute_batch(ROWS).unwrap();
    let plugin_line = "INSERT INTO crew_task_history (task_id, at, speaker, what) \
                       VALUES ('taaaaa', 4, 'plugin', 'stopped')";
    assert!(conn.execute(plugin_line, []).is_err(), "no plugins before");
    drop(conn);

    let store = Store::open(&path).unwrap();
    let history: Vec<(Option<String>, String, Option<String>)> = store
        .crew_history("taaaaa")
        .unwrap()
        .into_iter()
        .map(|entry| (entry.speaker, entry.what, entry.plugin))
        .collect();
    assert_eq!(
        history,
        [
            (None, "created".to_owned(), None),
            (Some("you".to_owned()), "stopped".to_owned(), None),
        ]
    );
    let messages: Vec<(String, String)> = store
        .crew_messages()
        .unwrap()
        .into_iter()
        .map(|message| (message.id, message.speaker))
        .collect();
    assert_eq!(messages, [("s1".to_owned(), "lead".to_owned())]);
    let ask = store.crew_ask("k0001").unwrap().unwrap();
    assert_eq!(
        (
            ask.answered_by.as_deref(),
            ask.answer.as_deref(),
            ask.plugin
        ),
        (Some("user"), Some("Yes"), None)
    );
    assert_eq!(
        store.crew_pause_by().unwrap(),
        Some((Timestamp::from_millisecond(5).unwrap(), None))
    );
}

/// A plugin is one more who, with which plugin beside it; nobody else is, and a plugin neither
/// writes a handbook nor decides a lineup.
#[test]
fn a_plugin_is_one_more_who_and_only_where_it_acts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..through_pilot_names()]).unwrap();
    conn.execute_batch(ROWS).unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let plugin = r#"{"id":"p1","slug":"tidy","name":"Tidy"}"#;
    store
        .add_crew_history(
            "taaaaa",
            &CrewHistoryRecord {
                at: Timestamp::from_millisecond(6).unwrap(),
                speaker: Some("plugin".into()),
                what: "stopped".into(),
                text: None,
                plugin: Some(plugin.into()),
            },
        )
        .unwrap();
    let last = store.crew_history("taaaaa").unwrap().pop().unwrap();
    assert_eq!(
        (last.speaker.as_deref(), last.plugin.as_deref()),
        (Some("plugin"), Some(plugin))
    );
    store
        .conn
        .execute(
            "INSERT INTO crew_messages (id, task_id, speaker, text, at) \
             VALUES ('s2', 'taaaaa', 'plugin', 'Hi', 7)",
            [],
        )
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO crew_asks (id, goal_id, kind, body, state, created_at) \
             VALUES ('k0002', 'oaaaaa', 'report', '{\"text\":\"B\"}', 'open', 3)",
            [],
        )
        .unwrap();
    let at = Timestamp::from_millisecond(8).unwrap();
    assert!(
        store
            .settle_crew_ask("k0002", "dismissed", None, Some("plugin"), Some(plugin), at)
            .unwrap()
    );
    let ask = store.crew_ask("k0002").unwrap().unwrap();
    assert_eq!(
        (ask.answered_by.as_deref(), ask.plugin.as_deref()),
        (Some("plugin"), Some(plugin))
    );

    for refused in [
        "INSERT INTO crew_task_history (task_id, at, speaker, what) \
         VALUES ('taaaaa', 9, 'other', 'stopped')",
        "INSERT INTO crew_messages (id, task_id, speaker, text, at) \
         VALUES ('s3', 'taaaaa', 'other', 'Hi', 9)",
        "UPDATE crew_asks SET answered_by = 'other' WHERE id = 'k0001'",
        "UPDATE crew_projects SET handbook_by = 'plugin' WHERE id = 'gaaaaa'",
    ] {
        assert!(store.conn.execute(refused, []).is_err(), "{refused}");
    }
}

/// Paused by a plugin: which one stays with the pause; the person's pause is theirs.
#[test]
fn who_paused_stays_with_the_pause() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(&directory.path().join("state.db")).unwrap();
    let since = Timestamp::from_millisecond(10).unwrap();
    let plugin = r#"{"id":"p1","slug":"tidy","name":"Tidy"}"#;
    store.set_crew_pause_by(Some(since), Some(plugin)).unwrap();
    // Paused already: the first stays.
    store
        .set_crew_pause(Some(Timestamp::from_millisecond(11).unwrap()))
        .unwrap();
    assert_eq!(
        store.crew_pause_by().unwrap(),
        Some((since, Some(plugin.to_owned())))
    );
    assert_eq!(store.crew_pause().unwrap(), Some(since));
    store.set_crew_pause(None).unwrap();
    store.set_crew_pause(Some(since)).unwrap();
    assert_eq!(store.crew_pause_by().unwrap(), Some((since, None)));
}
