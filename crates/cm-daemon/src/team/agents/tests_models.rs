//! Models and reasoning efforts: asked of the agent itself, and checked at registration.

use std::collections::HashMap;
use std::path::PathBuf;

use cm_proto::{HostAgentKind, NewHostAgent};

use super::fake;
use crate::team::agents::Agent;
use crate::team::agents::options::{Offered, offered_key, offered_to};
use crate::team::tests::fixture;

#[test]
fn a_codex_home_never_asked_reads_the_default_homes_list() {
    let agent = Agent {
        id: "a1".into(),
        name: "Codex".into(),
        kind: HostAgentKind::Codex,
        cli: None,
        program: PathBuf::from("/usr/bin/true"),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: None,
        codex_home: Some("/srv/work-codex".into()),
    };
    let default = offered_key(agent.kind, &agent.program, None);
    let own = offered_key(agent.kind, &agent.program, agent.codex_home.as_deref());
    let listed = || {
        let mut offered = Offered::default();
        offered.set_read(Vec::new());
        offered
    };
    let mut offered = HashMap::new();
    assert!(offered_to(&offered, &agent).is_none());
    offered.insert(default.clone(), listed());
    assert!(std::ptr::eq(
        offered_to(&offered, &agent).unwrap(),
        &offered[&default]
    ));
    offered.insert(own.clone(), listed());
    assert!(std::ptr::eq(
        offered_to(&offered, &agent).unwrap(),
        &offered[&own]
    ));
}

#[tokio::test]
async fn agent_options_come_from_the_agent_itself() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let codex = fake(&control, "codex");
    let options = fixture
        .team
        .agent_options(cm_proto::AgentOptionsQuery {
            kind: HostAgentKind::Codex,
            program: codex.display().to_string(),
            refresh: false,
            codex_home: None,
        })
        .await
        .unwrap();
    assert_eq!(options.problem, None);
    let ids: Vec<&str> = options
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    assert_eq!(ids, ["gpt-a", "gpt-b"]);
    assert_eq!(options.models[0].default_effort.as_deref(), Some("low"));
    assert!(!control.join("count").exists(), "asking is not a task run");

    let claude = fake(&fixture.root.join("claude"), "claude");
    let options = fixture
        .team
        .agent_options(cm_proto::AgentOptionsQuery {
            kind: HostAgentKind::ClaudeCode,
            program: claude.display().to_string(),
            refresh: true,
            codex_home: None,
        })
        .await
        .unwrap();
    assert_eq!(options.models[0].id, "default");
    assert!(options.models[0].is_default);
    assert!(options.models[1].efforts.is_empty());
    let shown = serde_json::to_string(&options).unwrap();
    assert!(
        !shown.contains("never@"),
        "only the models are read: {shown}"
    );

    for (kind, program) in [
        (HostAgentKind::Gemini, codex.display().to_string()),
        (
            HostAgentKind::Codex,
            fixture.root.join("missing").display().to_string(),
        ),
    ] {
        let options = fixture
            .team
            .agent_options(cm_proto::AgentOptionsQuery {
                kind,
                program,
                refresh: false,
                codex_home: None,
            })
            .await
            .unwrap();
        assert!(options.models.is_empty());
        assert!(options.problem.is_some(), "{kind:?}");
    }
    let relative = fixture
        .team
        .agent_options(cm_proto::AgentOptionsQuery {
            kind: HostAgentKind::Codex,
            program: "codex".into(),
            refresh: false,
            codex_home: None,
        })
        .await
        .unwrap_err();
    assert_eq!(relative.code, cm_proto::ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn only_codex_takes_an_absolute_home_to_list_from() {
    let fixture = fixture().await;
    let codex = fake(&fixture.root.join("codex"), "codex");
    let query = |kind, codex_home: &str| cm_proto::AgentOptionsQuery {
        kind,
        program: codex.display().to_string(),
        refresh: false,
        codex_home: Some(codex_home.to_owned()),
    };
    let home = fixture.root.join("work").display().to_string();
    for (kind, refused) in [
        (HostAgentKind::Codex, "work"),
        (HostAgentKind::ClaudeCode, home.as_str()),
    ] {
        let error = fixture.team.agent_options(query(kind, refused)).await;
        assert_eq!(error.unwrap_err().param("codexHome"), Some("invalid"));
    }
    let options = fixture
        .team
        .agent_options(query(HostAgentKind::Codex, &home))
        .await
        .unwrap();
    assert!(!options.models.is_empty(), "{options:?}");
}

#[tokio::test]
async fn registered_models_and_efforts_must_be_offered() {
    let fixture = fixture().await;
    let codex = fake(&fixture.root.join("codex"), "codex");
    let new = |model: Option<&str>, effort: Option<&str>| NewHostAgent {
        name: format!("Codex {model:?} {effort:?}"),
        kind: HostAgentKind::Codex,
        cli: None,
        program: codex.display().to_string(),
        args: Vec::new(),
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        concurrency: 1,
        codex_home: None,
    };
    for (model, effort) in [
        (Some("gpt-z"), None),
        (Some("gpt-b"), Some("high")),
        (None, Some("medium")),
    ] {
        let refused = fixture
            .team
            .add_agent(new(model, effort))
            .await
            .unwrap_err();
        assert_eq!(
            refused.code,
            cm_proto::ErrorCode::InvalidRequest,
            "{model:?} {effort:?}"
        );
    }
    let agent = fixture
        .team
        .add_agent(new(Some("gpt-b"), Some("medium")))
        .await
        .unwrap();
    assert_eq!(
        (agent.model.as_deref(), agent.effort.as_deref()),
        (Some("gpt-b"), Some("medium"))
    );
    fixture
        .team
        .add_agent(new(None, Some("high")))
        .await
        .unwrap();

    // When the list cannot be read, only the agent's own defaults are accepted.
    let silent = fake(&fixture.root.join("silent"), "silent");
    std::fs::write(
        &silent,
        "#!/bin/sh\ncase \"$1\" in --version) echo 1;; esac\nexit 1\n",
    )
    .unwrap();
    let mut unreadable = new(Some("gpt-a"), None);
    unreadable.program = silent.display().to_string();
    let refused = fixture
        .team
        .add_agent(unreadable.clone())
        .await
        .unwrap_err();
    assert!(
        refused.message.contains("leave the model and effort empty"),
        "{}",
        refused.message
    );
    unreadable.model = None;
    fixture.team.add_agent(unreadable).await.unwrap();
}
