use super::*;

fn record(id: &str, name: &str) -> HostAgentRecord {
    HostAgentRecord {
        id: id.into(),
        name: name.into(),
        kind: "custom".into(),
        cli: None,
        program: "/opt/agents/run".into(),
        args: vec!["--quiet".into(), "a b".into()],
        model: Some("fast".into()),
        effort: None,
        concurrency: 2,
        version: None,
        created_at: Timestamp::from_millisecond(1).unwrap(),
        codex_home: None,
    }
}

#[test]
fn agents_round_trip_in_the_order_they_were_added() {
    let mut store = Store::open_in_memory().unwrap();
    let first = record("a0001", "Runner");
    let mut second = record("a0002", "Codex");
    second.kind = "codex".into();
    second.args = Vec::new();
    second.created_at = Timestamp::from_millisecond(2).unwrap();
    store.add_host_agent(&second).unwrap();
    store.add_host_agent(&first).unwrap();
    assert_eq!(store.list_host_agents().unwrap(), [first.clone(), second]);
    assert_eq!(store.host_agent("a0001").unwrap(), Some(first));
    assert_eq!(store.host_agent("a9999").unwrap(), None);
}

#[test]
fn names_are_unique_ignoring_case() {
    let mut store = Store::open_in_memory().unwrap();
    store.add_host_agent(&record("a0001", "Codex")).unwrap();
    assert!(matches!(
        store.add_host_agent(&record("a0002", "codex")),
        Err(StoreError::NameTaken(name)) if name == "codex"
    ));
    store.add_host_agent(&record("a0002", "Gemini")).unwrap();
    let mut renamed = record("a0002", "CODEX");
    assert!(matches!(
        store.update_host_agent(&renamed),
        Err(StoreError::NameTaken(_))
    ));
    renamed.name = "Gemini Pro".into();
    store.update_host_agent(&renamed).unwrap();
    let mut same = record("a0001", "Codex");
    same.concurrency = 4;
    store.update_host_agent(&same).unwrap();
    assert_eq!(store.host_agent("a0001").unwrap().unwrap().concurrency, 4);
}

#[test]
fn updates_keep_the_kind_and_versions_are_remembered() {
    let mut store = Store::open_in_memory().unwrap();
    store.add_host_agent(&record("a0001", "Runner")).unwrap();
    let mut changed = record("a0001", "Runner 2");
    changed.kind = "codex".into();
    changed.args = Vec::new();
    store.update_host_agent(&changed).unwrap();
    store
        .set_host_agent_version("a0001", Some("runner 1.0"))
        .unwrap();
    let stored = store.host_agent("a0001").unwrap().unwrap();
    assert_eq!(stored.kind, "custom");
    assert_eq!(stored.name, "Runner 2");
    assert!(stored.args.is_empty());
    assert_eq!(stored.version.as_deref(), Some("runner 1.0"));
    assert!(matches!(
        store.update_host_agent(&record("a9999", "Other")),
        Err(StoreError::NotFound { what: "agent", .. })
    ));
    assert!(matches!(
        store.remove_host_agent("a9999"),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn efforts_are_kept_and_concurrency_has_no_upper_limit() {
    let mut store = Store::open_in_memory().unwrap();
    let mut codex = record("a0001", "Codex");
    codex.kind = "codex".into();
    codex.effort = Some("max".into());
    codex.concurrency = 40;
    store.add_host_agent(&codex).unwrap();
    assert_eq!(store.host_agent("a0001").unwrap(), Some(codex.clone()));
    codex.effort = None;
    store.update_host_agent(&codex).unwrap();
    assert_eq!(store.host_agent("a0001").unwrap().unwrap().effort, None);
    let mut none = record("a0002", "None");
    none.concurrency = 0;
    assert!(store.add_host_agent(&none).is_err(), "at least one");
}
