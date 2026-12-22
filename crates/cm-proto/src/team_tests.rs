use serde_json::json;

use super::*;

fn opencode() -> AgentCli {
    AgentCli {
        id: "opencode".into(),
        name: "OpenCode".into(),
        takes_model: false,
        lists_models: false,
        efforts: Vec::new(),
        effort_needs_model: false,
    }
}

#[test]
fn a_catalog_cli_says_only_what_it_takes() {
    let cli = AgentCli {
        takes_model: true,
        efforts: vec!["low".into(), "max".into()],
        effort_needs_model: true,
        ..opencode()
    };
    let value = serde_json::to_value(&cli).unwrap();
    assert_eq!(
        value,
        json!({
            "id": "opencode", "name": "OpenCode", "takesModel": true,
            "efforts": ["low", "max"], "effortNeedsModel": true
        })
    );
    assert_eq!(serde_json::from_value::<AgentCli>(value).unwrap(), cli);
    let earlier = json!({"id": "opencode", "name": "OpenCode"});
    assert_eq!(
        serde_json::from_value::<AgentCli>(earlier).unwrap(),
        opencode()
    );
}

#[test]
fn asking_for_models_names_the_cli_of_a_catalog_agent_alone() {
    let query: AgentOptionsQuery = serde_json::from_value(json!({
        "kind": "codex", "program": "/bin/codex"
    }))
    .unwrap();
    assert_eq!((query.cli.as_deref(), query.refresh), (None, false));
    let text = serde_json::to_string(&query).unwrap();
    assert!(!text.contains("\"cli\""), "{text}");
    let query: AgentOptionsQuery = serde_json::from_value(json!({
        "kind": "cli", "cli": "opencode", "program": "/bin/opencode", "refresh": true
    }))
    .unwrap();
    assert_eq!(query.cli.as_deref(), Some("opencode"));
}

#[test]
fn catalog_agents_round_trip_with_their_cli() {
    let agent = HostAgent {
        id: "a7k2x".into(),
        name: "OpenCode".into(),
        kind: HostAgentKind::Cli,
        cli: Some(opencode()),
        program: "/opt/homebrew/bin/opencode".into(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: Some("1.18.30".into()),
        problem: None,
        codex_home: None,
    };
    let value = serde_json::to_value(&agent).unwrap();
    assert_eq!(value["kind"], "cli");
    assert_eq!(value["cli"], json!({"id": "opencode", "name": "OpenCode"}));
    assert_eq!(serde_json::from_value::<HostAgent>(value).unwrap(), agent);

    let found = DetectedHostAgent {
        kind: HostAgentKind::Cli,
        cli: Some(opencode()),
        program: "/opt/homebrew/bin/opencode".into(),
        version: None,
    };
    let text = serde_json::to_string(&found).unwrap();
    assert_eq!(
        serde_json::from_str::<DetectedHostAgent>(&text).unwrap(),
        found
    );

    let added: NewHostAgent = serde_json::from_value(json!({
        "name": "Goose", "kind": "cli", "cli": "goose", "program": "/bin/goose"
    }))
    .unwrap();
    assert_eq!(
        (added.kind, added.cli.as_deref()),
        (HostAgentKind::Cli, Some("goose"))
    );
}

#[test]
fn agents_from_before_the_catalog_still_read_and_write_the_same() {
    let saved = json!({
        "id": "a0001", "name": "Codex", "kind": "codex", "program": "/bin/codex",
        "args": [], "concurrency": 2
    });
    let agent: HostAgent = serde_json::from_value(saved).unwrap();
    assert_eq!(
        (agent.kind, agent.cli.as_ref()),
        (HostAgentKind::Codex, None)
    );
    assert!(
        !serde_json::to_string(&agent).unwrap().contains("\"cli\""),
        "nothing new is written for the kinds that were there"
    );

    let added: NewHostAgent = serde_json::from_value(json!({
        "name": "Gemini", "kind": "gemini", "program": "/bin/gemini"
    }))
    .unwrap();
    assert_eq!((added.cli, added.concurrency), (None, 1));

    let found: DetectedHostAgent = serde_json::from_value(json!({
        "kind": "antigravity", "program": "/bin/agy", "version": "1.5.8"
    }))
    .unwrap();
    assert_eq!(found.cli, None);

    assert!(
        serde_json::from_value::<NewHostAgent>(json!({
            "name": "x", "kind": "cli", "cli": "goose", "program": "/bin/x", "flags": []
        }))
        .is_err(),
        "unknown fields are still refused"
    );
}
