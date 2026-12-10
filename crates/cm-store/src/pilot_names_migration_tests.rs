use cm_model::InstanceId;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

const PILOT_NAMES: &str = include_str!("../migrations/0070_crew_pilot_names.sql");

/// Every migration up to `0069_remote_terminal.sql`; `0070_crew_pilot_names.sql` comes after
/// it, whatever else does.
fn through_remote_terminal() -> usize {
    let remote_terminal = M::up(include_str!("../migrations/0069_remote_terminal.sql"));
    MIGRATIONS
        .iter()
        .position(|migration| *migration == remote_terminal)
        .expect("0069 is a migration")
        + 1
}

fn insert_account(conn: &Connection, slot: i64, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options) \
         VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, ?2, 0, 0, 0, \
         ?4, 0, '[]')",
        rusqlite::params![
            id.to_string(),
            slot,
            name,
            crate::hardware::encode(&crate::fixture_hardware()),
        ],
    )
    .unwrap();
    crate::browser::insert(conn, id).unwrap();
    id
}

/// A project with a goal, and its cards: (id, name, pilot). A pilot card is the account's it
/// names; any other card is the agent's.
fn insert_project(conn: &Connection, project: &str, cards: &[(&str, &str, Option<InstanceId>)]) {
    let goal = format!("o{}", &project[1..]);
    conn.execute(
        "INSERT INTO crew_projects (id, folders, created_at, updated_at) VALUES (?1, '[]', 1, 1)",
        [project],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO crew_goals (id, project_id, title, folder, state, created_at, updated_at) \
         VALUES (?1, ?2, 'Ship', '/repo', 'idle', 1, 1)",
        [&goal, project],
    )
    .unwrap();
    for (position, (id, name, pilot)) in (0_i64..).zip(cards) {
        let account = pilot.map(|account| account.to_string());
        let agent = pilot.is_none().then_some("a0001");
        conn.execute(
            "INSERT INTO crew_members (id, project_id, name, avatar, instance_id, agent_id, \
             is_lead, position) VALUES (?1, ?2, ?3, '{\"kind\":\"icon\",\"icon\":\"lead\",\
             \"color\":\"amber\"}', ?4, ?5, ?6, ?7)",
            rusqlite::params![id, project, name, account, agent, pilot.is_some(), position],
        )
        .unwrap();
    }
}

fn insert_lineup(conn: &Connection, id: &str, project: &str, state: &str, body: &str) {
    conn.execute(
        "INSERT INTO crew_lineups (id, project_id, goal_id, conversation, body, state, \
         created_at) VALUES (?1, ?2, ?3, 'c', ?4, ?5, 1)",
        rusqlite::params![id, project, format!("o{}", &project[1..]), body, state],
    )
    .unwrap();
}

/// A proposed card as the daemon keeps it: `[card, reason]`.
fn proposed(name: &str, worker: &Value, is_lead: bool) -> Value {
    let mut card = json!({ "name": name, "worker": worker });
    if is_lead {
        card["isLead"] = json!(true);
    }
    json!([card, "why"])
}

fn body(cards: Vec<Value>) -> String {
    json!({ "intro": "Two \"cards\",\nnothing else", "cards": cards }).to_string()
}

fn names(store: &Store) -> Vec<(String, String, bool)> {
    store
        .crew_projects()
        .unwrap()
        .into_iter()
        .flat_map(|project| project.members)
        .map(|member| (member.id, member.name, member.is_lead))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn lineup(store: &Store, id: &str) -> Value {
    serde_json::from_str(&store.crew_lineup(id).unwrap().unwrap().body).unwrap()
}

/// A pilot card still called by its old default, alone or numbered as the conversion numbers
/// it, takes the new one in its language, and a pending lineup's card follows the card it names;
/// a name the person gave, a card that does not pilot, a name another card has already and what
/// was decided stay.
#[test]
fn pilot_cards_called_by_the_old_word_are_called_pilots() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(
        &mut conn,
        Some(&path),
        &MIGRATIONS[..through_remote_terminal()],
    )
    .unwrap();
    let (work, home) = (
        insert_account(&conn, 1, "Work"),
        insert_account(&conn, 2, "Home"),
    );
    conn.execute(
        "INSERT INTO host_agents (id, name, kind, program, concurrency, created_at) \
         VALUES ('a0001', 'Codex', 'codex', '/usr/bin/codex', 1, 0)",
        [],
    )
    .unwrap();
    let (work, home) = (Some(work), Some(home));
    insert_project(
        &conn,
        "gtwaaa",
        &[
            ("mtw001", "監工", work),
            ("mtw002", "Lead", None),
            ("mtw003", "監工 2", home),
        ],
    );
    insert_project(&conn, "gcnaaa", &[("mcn001", "监工", work)]);
    insert_project(&conn, "gjaaaa", &[("mja001", "監督", work)]);
    insert_project(
        &conn,
        "genaaa",
        &[("men001", "Lead", work), ("men002", "Lead 3", home)],
    );
    insert_project(&conn, "gownaa", &[("mown01", "Captain", work)]);
    insert_project(
        &conn,
        "gtaken",
        &[("mtak01", "Lead", work), ("mtak02", "PILOT", None)],
    );
    insert_project(
        &conn,
        "gtakn2",
        &[("mtkn01", "監工 2", work), ("mtkn02", "駕駛員 2", None)],
    );
    insert_project(
        &conn,
        "gnotnb",
        &[
            ("mnot01", "監工2x", work),
            ("mnot02", "監工 二", home),
            ("mnot03", "監工 4", None),
        ],
    );
    let worker = |account: Option<InstanceId>| json!({ "account": account.unwrap().to_string() });
    let agent = json!({ "agent": "a0001" });
    let keeps = body(vec![
        proposed("監工", &worker(work), true),
        proposed("Lead", &agent, false),
        proposed("監工 2", &worker(home), true),
    ]);
    insert_lineup(&conn, "ltwpen", "gtwaaa", "pending", &keeps);
    insert_lineup(&conn, "ltwold", "gtwaaa", "applied", &keeps);
    let demotes = body(vec![
        proposed("Lead", &worker(work), false),
        proposed("lead 3", &worker(home), true),
    ]);
    insert_lineup(&conn, "lenpen", "genaaa", "pending", &demotes);
    let new_pilots = body(vec![
        proposed("監督", &worker(work), true),
        proposed("監工 5", &worker(home), true),
        proposed("Lead", &agent, false),
    ]);
    insert_lineup(&conn, "lownpe", "gownaa", "pending", &new_pilots);
    let taken = body(vec![proposed("Lead", &worker(work), true)]);
    insert_lineup(&conn, "ltaken", "gtaken", "pending", &taken);
    insert_lineup(&conn, "lnojsn", "gownaa", "pending", "not JSON");
    drop(conn);

    let store = Store::open(&path).unwrap();
    let card = |id: &str, name: &str, is_lead: bool| (id.to_owned(), name.to_owned(), is_lead);
    assert_eq!(
        names(&store),
        [
            card("mcn001", "驾驶员", true),
            card("men001", "Pilot", true),
            card("men002", "Pilot 3", true),
            card("mja001", "パイロット", true),
            card("mnot01", "監工2x", true),
            card("mnot02", "監工 二", true),
            card("mnot03", "監工 4", false),
            card("mown01", "Captain", true),
            card("mtak01", "Lead", true),
            card("mtak02", "PILOT", false),
            card("mtkn01", "監工 2", true),
            card("mtkn02", "駕駛員 2", false),
            card("mtw001", "駕駛員", true),
            card("mtw002", "Lead", false),
            card("mtw003", "駕駛員 2", true),
        ]
    );
    let renamed = |cards: Vec<Value>| -> Value { serde_json::from_str(&body(cards)).unwrap() };
    assert_eq!(
        lineup(&store, "ltwpen"),
        renamed(vec![
            proposed("駕駛員", &worker(work), true),
            proposed("Lead", &agent, false),
            proposed("駕駛員 2", &worker(home), true),
        ])
    );
    assert_eq!(
        lineup(&store, "ltwold"),
        serde_json::from_str::<Value>(&keeps).unwrap(),
        "what was decided stays as it was"
    );
    assert_eq!(
        lineup(&store, "lenpen"),
        renamed(vec![
            proposed("Pilot", &worker(work), false),
            proposed("Pilot 3", &worker(home), true),
        ]),
        "each names the card that was renamed, case aside"
    );
    assert_eq!(
        lineup(&store, "lownpe"),
        renamed(vec![
            proposed("パイロット", &worker(work), true),
            proposed("駕駛員 5", &worker(home), true),
            proposed("Lead", &agent, false),
        ])
    );
    assert_eq!(
        lineup(&store, "ltaken"),
        serde_json::from_str::<Value>(&taken).unwrap()
    );
    assert_eq!(
        store.crew_lineup("lnojsn").unwrap().unwrap().body,
        "not JSON"
    );

    let before = (names(&store), lineup(&store, "ltwpen"));
    store.conn.execute_batch(PILOT_NAMES).unwrap();
    assert_eq!(
        (names(&store), lineup(&store, "ltwpen")),
        before,
        "once is all it does"
    );
}
