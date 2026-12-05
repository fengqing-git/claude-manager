use cm_model::InstanceId;

use super::*;

/// Tasks stored before agents existed keep everything and name their helper.
#[test]
fn tasks_from_before_agents_keep_their_helper_and_get_its_name() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..21]).unwrap();
    let (leader, helper) = (InstanceId::generate(), InstanceId::generate());
    for (slot, id, name) in [(1, leader, "Main"), (2, helper, "Lucky")] {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
             memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, hardware) \
             VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, ?4)",
            rusqlite::params![
                id.to_string(),
                slot,
                name,
                crate::hardware::encode(&crate::fixture_hardware())
            ],
        )
        .unwrap();
        crate::browser::insert(&conn, id).unwrap();
    }
    conn.execute(
        "INSERT INTO team_jobs (id, leader_id, helper_id, title, state, branch, worktree, base, \
         session_id, timeout_minutes, worked_seconds, pending_message, cleaned, run_started_at, \
         created_at, updated_at) VALUES ('t0001', ?1, ?2, 'Fix', 'paused', 'cm/lucky/t0001', \
         '/r/.claude/worktrees/cm-lucky-t0001', 'abc', 's1', 60, 7, 'go on', 1, 5, 3, 4)",
        rusqlite::params![leader.to_string(), helper.to_string()],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let jobs = store.list_team_jobs().unwrap();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job.helper, Some(helper));
    assert_eq!(job.agent, None);
    assert_eq!(job.helper_name, "Lucky");
    assert_eq!(job.session_id.as_deref(), Some("s1"));
    assert_eq!(job.pending_message.as_deref(), Some("go on"));
    assert!(job.cleaned);
    assert_eq!(job.worked_seconds, 7);
    assert_eq!(
        job.run_started_at.map(jiff::Timestamp::as_millisecond),
        Some(5)
    );
    store.delete_instance(helper, false).unwrap();
    assert!(
        store.list_team_jobs().unwrap().is_empty(),
        "still goes with its helper"
    );
}

/// Agents registered before efforts existed keep their main accounts' lists.
#[test]
fn agents_from_before_efforts_keep_their_place_on_every_list() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..22]).unwrap();
    let leader = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, hardware) \
         VALUES (?1, 1, 'Main', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, ?2)",
        rusqlite::params![
            leader.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    crate::browser::insert(&conn, leader).unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO host_agents (id, name, kind, program, args, model, concurrency, version, \
         created_at) VALUES ('a0001', 'Codex', 'codex', '/bin/codex', '[]', 'gpt-5', 4, 'v1', 1), \
         ('a0002', 'Runner', 'custom', '/bin/run', '[\"-q\"]', NULL, 1, NULL, 2); \
         INSERT INTO team_settings (instance_id, enabled) VALUES ('{leader}', 1); \
         INSERT INTO team_agents (instance_id, agent_id, position) VALUES \
         ('{leader}', 'a0002', 0), ('{leader}', 'a0001', 1);"
    ))
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.team_settings(leader).unwrap().agents,
        ["a0002", "a0001"]
    );
    let codex = store.host_agent("a0001").unwrap().unwrap();
    assert_eq!(
        (codex.model.as_deref(), codex.effort.as_deref()),
        (Some("gpt-5"), None)
    );
    assert_eq!(codex.version.as_deref(), Some("v1"));
    assert_eq!(store.host_agent("a0002").unwrap().unwrap().args, ["-q"]);
    store.remove_host_agent("a0001").unwrap();
    assert_eq!(
        store.team_settings(leader).unwrap().agents,
        ["a0002"],
        "still cascades"
    );
}

/// Antigravity CLI can be registered, and agents from before keep their effort and lists.
#[test]
fn antigravity_joins_the_kinds_and_earlier_agents_keep_everything() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..24]).unwrap();
    let leader = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, hardware) \
         VALUES (?1, 1, 'Main', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, ?2)",
        rusqlite::params![
            leader.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    crate::browser::insert(&conn, leader).unwrap();
    assert!(
        conn.execute(
            "INSERT INTO host_agents (id, name, kind, program, concurrency, created_at) \
             VALUES ('a0009', 'Early', 'antigravity', '/bin/agy', 1, 1)",
            [],
        )
        .is_err(),
        "not a kind before 0025"
    );
    conn.execute_batch(&format!(
        "INSERT INTO host_agents (id, name, kind, program, args, model, effort, concurrency, \
         version, created_at) VALUES ('a0001', 'Codex', 'codex', '/bin/codex', '[]', 'gpt-5', \
         'high', 12, 'v1', 1); \
         INSERT INTO team_settings (instance_id, enabled) VALUES ('{leader}', 1); \
         INSERT INTO team_agents (instance_id, agent_id, position) VALUES ('{leader}', 'a0001', 0);"
    ))
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    let codex = store.host_agent("a0001").unwrap().unwrap();
    assert_eq!(
        (codex.effort.as_deref(), codex.concurrency),
        (Some("high"), 12)
    );
    assert_eq!(store.team_settings(leader).unwrap().agents, ["a0001"]);
    let antigravity = crate::HostAgentRecord {
        id: "a0002".into(),
        name: "Antigravity".into(),
        kind: "antigravity".into(),
        cli: None,
        program: "/bin/agy".into(),
        args: Vec::new(),
        model: Some("gemini-3.8-flash-low".into()),
        effort: Some("low".into()),
        concurrency: 2,
        version: Some("1.5.8".into()),
        created_at: jiff::Timestamp::from_second(3).unwrap(),
        codex_home: None,
    };
    store.add_host_agent(&antigravity).unwrap();
    assert_eq!(store.host_agent("a0002").unwrap().unwrap(), antigravity);
    store.remove_host_agent("a0001").unwrap();
    assert!(
        store.team_settings(leader).unwrap().agents.is_empty(),
        "still cascades"
    );
}

/// Catalog CLIs join the kinds with their catalog id; agents from before keep everything.
#[test]
fn catalog_clis_join_the_kinds_and_earlier_agents_keep_everything() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..29]).unwrap();
    let leader = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, hardware) \
         VALUES (?1, 1, 'Main', 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, 0, 0, 0, ?2)",
        rusqlite::params![
            leader.to_string(),
            crate::hardware::encode(&crate::fixture_hardware())
        ],
    )
    .unwrap();
    crate::browser::insert(&conn, leader).unwrap();
    assert!(
        conn.execute(
            "INSERT INTO host_agents (id, name, kind, program, concurrency, created_at) \
             VALUES ('a0009', 'Early', 'cli', '/bin/goose', 1, 1)",
            [],
        )
        .is_err(),
        "not a kind before 0030"
    );
    conn.execute_batch(&format!(
        "INSERT INTO host_agents (id, name, kind, program, args, model, effort, concurrency, \
         version, created_at) VALUES ('a0001', 'Agy', 'antigravity', '/bin/agy', '[]', \
         'gemini-3.8-flash-low', 'low', 3, '1.5.8', 1), \
         ('a0002', 'Runner', 'custom', '/bin/run', '[\"-q\"]', NULL, NULL, 1, NULL, 2); \
         INSERT INTO team_settings (instance_id, enabled) VALUES ('{leader}', 1); \
         INSERT INTO team_agents (instance_id, agent_id, position) VALUES \
         ('{leader}', 'a0002', 0), ('{leader}', 'a0001', 1);"
    ))
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(
        store.team_settings(leader).unwrap().agents,
        ["a0002", "a0001"]
    );
    let agy = store.host_agent("a0001").unwrap().unwrap();
    assert_eq!(
        (agy.kind.as_str(), agy.cli.as_deref(), agy.effort.as_deref()),
        ("antigravity", None, Some("low"))
    );
    assert_eq!(store.host_agent("a0002").unwrap().unwrap().args, ["-q"]);

    let goose = crate::HostAgentRecord {
        id: "a0003".into(),
        name: "Goose".into(),
        kind: "cli".into(),
        cli: Some("goose".into()),
        program: "/opt/homebrew/bin/goose".into(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: Some("1.52.0".into()),
        created_at: jiff::Timestamp::from_second(3).unwrap(),
        codex_home: None,
    };
    store.add_host_agent(&goose).unwrap();
    assert_eq!(store.host_agent("a0003").unwrap().unwrap(), goose);
    let unnamed = crate::HostAgentRecord {
        id: "a0004".into(),
        name: "Unnamed".into(),
        cli: None,
        ..goose.clone()
    };
    assert!(
        store.add_host_agent(&unnamed).is_err(),
        "a cli agent names its CLI"
    );
    let mixed = crate::HostAgentRecord {
        id: "a0005".into(),
        name: "Mixed".into(),
        kind: "codex".into(),
        ..goose
    };
    assert!(
        store.add_host_agent(&mixed).is_err(),
        "only a cli agent has one"
    );
    store.remove_host_agent("a0001").unwrap();
    assert_eq!(
        store.team_settings(leader).unwrap().agents,
        ["a0002"],
        "still cascades"
    );
}
