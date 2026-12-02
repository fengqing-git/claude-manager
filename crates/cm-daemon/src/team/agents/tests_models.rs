//! Models and reasoning efforts: asked of the agent itself, and checked at registration.

use cm_proto::{HostAgentKind, NewHostAgent};

use super::fake;
use crate::team::tests::fixture;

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
        })
        .await
        .unwrap_err();
    assert_eq!(relative.code, cm_proto::ErrorCode::InvalidRequest);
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
