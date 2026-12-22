//! Models and reasoning efforts: asked of the agent itself, and checked at registration.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_proto::{HostAgentKind, NewHostAgent};

use super::fake;
use crate::team::agents::Agent;
use crate::team::agents::options::{Asked, Offered, offered_to};
use crate::team::tests::{Fixture, fixture};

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
    let own = Asked::of(&agent);
    let default = Asked {
        codex_home: None,
        ..own
    };
    let (default, own) = (default.key(), own.key());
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
            cli: None,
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
            cli: None,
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
                cli: None,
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
            cli: None,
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
        cli: None,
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

/// A shell script as a catalog CLI's program; what `team.agentOptions` answers of it.
async fn options_of(
    fixture: &Fixture,
    cli: &str,
    name: &str,
    body: &str,
    refresh: bool,
) -> cm_proto::AgentOptions {
    let program = fixture.root.join(name);
    let root = fixture.root.display();
    std::fs::write(&program, format!("#!/bin/sh\nROOT='{root}'\n{body}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let query = cm_proto::AgentOptionsQuery {
        kind: HostAgentKind::Cli,
        cli: Some(cli.to_owned()),
        program: program.display().to_string(),
        refresh,
        codex_home: None,
    };
    fixture.team.agent_options(query).await.unwrap()
}

fn efforts(options: &cm_proto::AgentOptions) -> Vec<(&str, Vec<&str>)> {
    let models = options.models.iter();
    models
        .map(|model| {
            let efforts = model.efforts.iter().map(String::as_str);
            (model.id.as_str(), efforts.collect())
        })
        .collect()
}

#[tokio::test]
async fn a_catalog_cli_lists_its_models_as_its_version_does() {
    let fixture = fixture().await;
    let old = r#"case "$*" in
--version) echo 1.18.30;;
"models --verbose") echo asked >> "$ROOT/asked"; pwd > "$ROOT/cwd"; ls -A > "$ROOT/found"
cat <<'LIST'
opencode/big-pickle
{
  "name": "Big Pickle",
  "variants": {}
}
openai/gpt-5.6
{
  "name": "GPT-5.6",
  "variants": {
    "xhigh": {},
    "low": {}
  }
}
LIST
;;
*) exit 3;; esac"#;
    let options = options_of(&fixture, "opencode", "opencode-1", old, false).await;
    assert_eq!(options.problem, None);
    let listed = [
        ("opencode/big-pickle", vec![]),
        ("openai/gpt-5.6", vec!["low", "xhigh"]),
    ];
    assert_eq!(efforts(&options), listed);
    assert_eq!(options.models[1].label, "GPT-5.6");
    let read = |name: &str| std::fs::read_to_string(fixture.root.join(name)).unwrap();
    assert_eq!(read("found"), "", "in an empty folder");
    assert!(!Path::new(read("cwd").trim()).exists(), "gone");
    options_of(&fixture, "opencode", "opencode-1", old, false).await;
    assert_eq!(read("asked"), "asked\n", "kept for a while");
    options_of(&fixture, "opencode", "opencode-1", old, true).await;
    assert_eq!(read("asked"), "asked\nasked\n");

    let new = r#"case "$*" in
--version) echo 2.6.6;;
"models --standalone") printf 'openai/gpt-5.6\n--yolo\nopenai/gpt-5.6\n';;
*) exit 3;; esac"#;
    let options = options_of(&fixture, "opencode", "opencode-2", new, false).await;
    let usual = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let listed = [("openai/gpt-5.6", usual.to_vec())];
    assert_eq!(efforts(&options), listed, "each model once, no option");
}

#[tokio::test]
async fn a_catalog_cli_that_lists_nothing_says_why_or_has_its_models_typed() {
    let fixture = fixture().await;
    let signed_out = "echo 'No models available. Use /login to log in.'";
    let options = options_of(&fixture, "pi", "pi", signed_out, false).await;
    assert!(options.models.is_empty());
    let signed_out = options.problem.unwrap();

    // What a failed list did print of its models is not read for the reason.
    let failed = r#"printf 'openai/gpt-5.6-auth\n'; echo 'panic' >&2; exit 2"#;
    let options = options_of(&fixture, "crush", "crush", failed, false).await;
    assert!(options.models.is_empty());
    assert_ne!(options.problem.unwrap(), signed_out);

    let silent = r#"echo run >> "$ROOT/run""#;
    let options = options_of(&fixture, "goose", "goose", silent, false).await;
    assert_eq!((options.models.len(), options.problem), (0, None));
    assert!(!fixture.root.join("run").exists(), "it has no list to ask");
}
