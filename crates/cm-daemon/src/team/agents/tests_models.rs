//! Models and reasoning efforts: asked of the agent itself, checked at registration, listed
//! for the main account, and picked per task.

use std::time::Duration;

use cm_proto::{HostAgentKind, NewHostAgent};
use serde_json::json;

use super::{CODEX_DONE, fake, recorded, register};
use crate::team::tests::fixture;

#[tokio::test]
async fn agent_options_come_from_the_agent_itself() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let codex = fake(&control, "codex", CODEX_DONE);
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

    let claude = fake(&fixture.root.join("claude"), "claude", "exit 0");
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
    let codex = fake(&fixture.root.join("codex"), "codex", CODEX_DONE);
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
    let silent = fake(&fixture.root.join("silent"), "silent", "exit 0");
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

/// What a person gives an agent in a role is checked against the agent's own list, as its
/// defaults are; an agent with no list Claude Manager can read takes none.
#[tokio::test]
async fn an_agents_model_and_effort_in_a_role_must_be_offered() {
    use crate::team::roles::choice::Choice;
    let fixture = fixture().await;
    let codex = fake(&fixture.root.join("codex"), "codex", CODEX_DONE);
    let add = |name: &str, kind: HostAgentKind, program: &std::path::Path| NewHostAgent {
        name: name.into(),
        kind,
        cli: None,
        program: program.display().to_string(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
    };
    let codex_id = fixture
        .team
        .add_agent(add("Codex", HostAgentKind::Codex, &codex))
        .await
        .unwrap()
        .id;
    let gemini_id = fixture
        .team
        .add_agent(add("Gemini", HostAgentKind::Gemini, &codex))
        .await
        .unwrap()
        .id;
    let choice = |model: Option<&str>, effort: Option<&str>| Choice {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
    };
    let check = |agent: &str, chosen: Choice| {
        let (team, worker) = (&fixture.team, cm_proto::TeamMemberRef::Agent(agent.into()));
        async move { team.check_member_choice(&worker, &chosen).await }
    };
    check(&codex_id, choice(Some("gpt-b"), Some("medium")))
        .await
        .unwrap();
    check(&codex_id, choice(None, Some("high"))).await.unwrap();
    check(&codex_id, Choice::default()).await.unwrap();
    for (chosen, field, reason) in [
        (choice(Some("opus"), None), "model", "unknown_model"),
        (
            choice(Some("gpt-a"), Some("medium")),
            "effort",
            "unknown_effort",
        ),
    ] {
        let refused = check(&codex_id, chosen).await.unwrap_err();
        assert_eq!(
            (refused.param("field"), refused.param("reason")),
            (Some(field), Some(reason)),
            "{}",
            refused.message
        );
    }
    let none = check(&gemini_id, choice(Some("gemini-pro"), None))
        .await
        .unwrap_err();
    assert_eq!(none.param("reason"), Some("no_choices"), "{}", none.message);
    check(&gemini_id, Choice::default()).await.unwrap();
    let gone = check("anope", choice(Some("gpt-a"), None))
        .await
        .unwrap_err();
    assert_eq!(gone.code, cm_proto::ErrorCode::NotFound);

    // A list that cannot be read takes nothing new.
    let silent = fake(&fixture.root.join("silent"), "silent", "exit 0");
    std::fs::write(
        &silent,
        "#!/bin/sh\ncase \"$1\" in --version) echo 1;; esac\nexit 1\n",
    )
    .unwrap();
    let silent_id = fixture
        .team
        .add_agent(add("Silent", HostAgentKind::Codex, &silent))
        .await
        .unwrap()
        .id;
    let unknown = check(&silent_id, choice(Some("gpt-a"), None))
        .await
        .unwrap_err();
    assert_eq!(
        unknown.param("reason"),
        Some("choices_unknown"),
        "{}",
        unknown.message
    );
}

#[tokio::test]
async fn the_main_account_picks_the_model_and_effort_for_each_task() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    let body = r###"case "$*" in
*resume*) printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"again"}}' '{"type":"turn.completed"}'; exit 0;;
esac
printf '%s\n' '{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"done"}}' '{"type":"turn.completed"}'"###;
    let program = fake(&control, "codex", body);
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;
    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let agent = answer["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|helper| helper["type"] == "agent")
        .cloned()
        .unwrap();
    assert_eq!(
        agent["models"],
        json!([
            {"id": "gpt-a", "label": "GPT A", "efforts": ["low", "high"], "defaultEffort": "low", "isDefault": true},
            {"id": "gpt-b", "label": "GPT B", "efforts": ["low", "medium"], "isDefault": false}
        ])
    );

    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": "Codex", "task": "x", "title": "t", "model": "gpt-b", "effort": "high"}),
        )
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("not an effort gpt-b takes"),
        "{answer}"
    );
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": "Codex", "task": "Rename a variable", "title": "Rename", "model": "gpt-b", "effort": "low"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    assert_eq!(fixture.waited(&job).await["state"], "review");
    let first = recorded(&control, "args", 1);
    assert!(
        first.contains("-m\ngpt-b\n-c\nmodel_reasoning_effort=\"low\"\n"),
        "{first}"
    );
    let done = fixture.team.job(&job).unwrap();
    assert_eq!(
        (done.model.as_deref(), done.effort.as_deref()),
        (Some("gpt-b"), Some("low"))
    );

    let (answer, is_error) = fixture
        .call("reply", json!({"job": job, "message": "Also the tests"}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(fixture.waited(&job).await["state"], "review");
    let again = recorded(&control, "args", 2);
    assert!(again.starts_with("exec\nresume\n"), "{again}");
    assert!(
        again.contains("-m\ngpt-b\n-c\nmodel_reasoning_effort=\"low\"\n"),
        "the task's choice stays: {again}"
    );
}

#[tokio::test]
async fn an_accounts_known_models_are_listed_and_checked() {
    let fixture = fixture().await;
    let helper = fixture.helper;
    let models = r#"[{"id":"default","label":"Default","efforts":["low","high"],"isDefault":true},{"id":"haiku","label":"Haiku","efforts":[],"isDefault":false}]"#;
    fixture
        .store
        .call(move |store| store.set_account_models(helper, models, jiff::Timestamp::now()))
        .await
        .unwrap();
    let (answer, _) = fixture.call("helpers", json!({})).await;
    assert_eq!(answer["helpers"][0]["models"][1]["id"], "haiku", "{answer}");
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t", "model": "haiku", "effort": "low"}),
        )
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("takes no reasoning effort"),
        "{answer}"
    );
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t", "model": "opus"}),
        )
        .await;
    assert!(is_error, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("not one of its models")
    );
}

#[tokio::test]
async fn an_accounts_models_are_asked_in_its_linux_and_kept() {
    let fixture = fixture().await;
    let (answer, _) = fixture.call("helpers", json!({})).await;
    assert!(
        answer["helpers"][0].get("models").is_none(),
        "never asked yet: {answer}"
    );
    let helper = fixture.helper;
    let mut kept = None;
    for _ in 0..200 {
        kept = fixture
            .store
            .call(move |store| store.account_models(helper))
            .await
            .unwrap();
        if kept.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (text, _) = kept.expect("the answer was kept");
    assert!(text.contains("\"sonnet\""), "{text}");
    assert!(!text.contains("never@"), "only the models are kept: {text}");
    let asked = fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .find(|(_, argv, _)| {
            argv.get(2)
                .is_some_and(|script| script.contains("claude-manager-models"))
        })
        .cloned()
        .unwrap();
    assert_eq!(asked.0, fixture.helper, "in the helper's own Linux");
    assert!(asked.1[2].contains("--strict-mcp-config"), "{:?}", asked.1);
    let (answer, _) = fixture.call("helpers", json!({})).await;
    assert_eq!(
        answer["helpers"][0]["models"][0]["efforts"],
        json!(["low", "max"])
    );
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t", "model": "sonnet", "effort": "max"}),
        )
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("not an effort sonnet takes")
    );
}

#[tokio::test]
async fn a_model_codex_refuses_is_no_longer_offered_and_the_task_falls_back() {
    let fixture = fixture().await;
    let control = fixture.root.join("codex");
    // As Codex refused gpt-5.5 under a ChatGPT sign-in, here for gpt-b.
    let refused = json!({"type": "error", "status": 400, "error": {
        "type": "invalid_request_error",
        "message": "The 'gpt-b' model is not supported when using Codex with a ChatGPT account.",
        "code": "model_not_found"
    }})
    .to_string();
    let lines = [
        json!({"type": "thread.started", "thread_id": "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}),
        json!({"type": "turn.started"}),
        json!({"type": "error", "message": refused}),
        json!({"type": "turn.failed", "error": {"message": refused}}),
    ]
    .map(|line| format!("{line}\n"))
    .concat();
    let program = fake(
        &control,
        "codex",
        r###"case "$*" in *gpt-b*) cat "$CONTROL/refused"; exit 1;; esac
printf '%s\n' '{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"done"}}' '{"type":"turn.completed"}'"###,
    );
    std::fs::write(control.join("refused"), lines).unwrap();
    std::fs::write(control.join("login"), "Logged in using ChatGPT\n").unwrap();
    register(
        &fixture,
        "Codex",
        HostAgentKind::Codex,
        &program,
        Vec::new(),
    )
    .await;

    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": "Codex", "task": "x", "title": "t", "model": "gpt-b", "effort": "medium"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "failed", "{snapshot}");
    let note = snapshot["note"].as_str().unwrap();
    assert!(
        note.starts_with(
            "Codex cannot use the model gpt-b: The 'gpt-b' model is not supported when using \
             Codex with a ChatGPT account. Claude Manager no longer offers gpt-b for Codex."
        ),
        "{note}"
    );
    assert!(
        snapshot.get("model").is_none() && snapshot.get("effort").is_none(),
        "the task takes the agent's defaults: {snapshot}"
    );

    let (answer, _) = fixture.call("helpers", json!({})).await;
    let agent = answer["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|helper| helper["type"] == "agent")
        .cloned()
        .unwrap();
    assert_eq!(agent["models"].as_array().unwrap().len(), 1, "{agent}");
    assert_eq!(agent["models"][0]["id"], "gpt-a");
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"agent": "Codex", "task": "x", "title": "t", "model": "gpt-b"}),
        )
        .await;
    assert!(is_error, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("not one of its models"),
        "{answer}"
    );

    let (answer, is_error) = fixture
        .call("reply", json!({"job": job, "message": "Try again"}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(fixture.waited(&job).await["state"], "review");
    let again = recorded(&control, "args", 2);
    assert!(again.starts_with("exec\nresume\n"), "{again}");
    assert!(
        !again.contains("gpt-b") && !again.contains("-m\n"),
        "{again}"
    );
}
