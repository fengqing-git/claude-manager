//! Catalog CLIs found on a fake `PATH` and registered, with fake programs (small shell scripts
//! in a scratch folder).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_proto::{ErrorCode, HostAgentKind, NewHostAgent};
use cm_store::HostAgentRecord;

use super::{Agent, Computer};
use crate::team::tests::fixture;

fn script(dir: &Path, name: &str, body: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// An agent of the catalog CLI `cli` with a model and an effort of its own.
fn new_with(cli: &str, model: Option<&str>, effort: Option<&str>, program: &Path) -> NewHostAgent {
    NewHostAgent {
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        ..new_cli(&format!("{cli} {model:?} {effort:?}"), Some(cli), program)
    }
}

fn new_cli(name: &str, cli: Option<&str>, program: &Path) -> NewHostAgent {
    NewHostAgent {
        name: name.into(),
        kind: HostAgentKind::Cli,
        cli: cli.map(str::to_owned),
        program: program.display().to_string(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        codex_home: None,
    }
}

#[tokio::test]
async fn detection_lists_catalog_clis_after_the_adapters_and_skips_namesakes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let bin = root.join("bin");
    for folder in [&bin, &root.join("home"), &root.join("pids")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    script(&bin, "codex", "echo 'codex-cli 0.163.0'", 0o755);
    script(&bin, "opencode", "echo '1.18.30'", 0o755);
    // The database migration tool of the same name.
    script(
        &bin,
        "goose",
        "case \"$1\" in --version) echo 'goose version: v3.24.1';; \
         *) echo 'Usage: goose [OPTIONS] DRIVER DBSTRING COMMAND';; esac",
        0o755,
    );
    script(
        &bin,
        "hermes",
        "echo 'Hermes Agent v0.22.2 (2026.9.24) · stable'",
        0o755,
    );
    script(&bin, "dsh", "echo '0.2.2'", 0o644);
    script(
        &bin,
        "pi",
        "case \"$1\" in --version) echo '1.5.0';; \
         --help) echo 'pi - AI coding assistant with read, bash, edit, write tools';; esac",
        0o755,
    );
    let computer = Computer::fixed(
        vec![
            ("PATH".into(), format!("relative:{}", bin.display())),
            ("HOME".into(), root.join("home").display().to_string()),
        ],
        root.join("pids"),
        root.join("home"),
        None,
    );
    let found = computer.detect().await;
    let shown: Vec<(HostAgentKind, Option<&str>, PathBuf, Option<&str>)> = found
        .iter()
        .map(|found| {
            (
                found.kind,
                found.cli.as_ref().map(|cli| cli.name.as_str()),
                PathBuf::from(&found.program),
                found.version.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                HostAgentKind::Codex,
                None,
                bin.join("codex"),
                Some("codex-cli 0.163.0")
            ),
            (
                HostAgentKind::Cli,
                Some("Hermes Agent"),
                bin.join("hermes"),
                Some("Hermes Agent v0.22.2 (2026.9.24) · stable")
            ),
            (
                HostAgentKind::Cli,
                Some("OpenCode"),
                bin.join("opencode"),
                Some("1.18.30")
            ),
            (
                HostAgentKind::Cli,
                Some("Pi"),
                bin.join("pi"),
                Some("1.5.0")
            ),
        ],
        "the migration tool and a file that cannot run are left out"
    );
    assert_eq!(
        found[2].cli.as_ref().map(|cli| cli.id.as_str()),
        Some("opencode")
    );
}

#[tokio::test]
async fn catalog_agents_name_a_known_cli_and_take_nothing_else() {
    let fixture = fixture().await;
    let program = script(&fixture.root, "goose", "exit 0", 0o755);
    let codex = NewHostAgent {
        kind: HostAgentKind::Codex,
        ..new_cli("Codex", Some("goose"), &program)
    };
    let with = |patch: fn(&mut NewHostAgent)| {
        let mut agent = new_cli("Goose", Some("goose"), &program);
        patch(&mut agent);
        agent
    };
    for (refused, why) in [
        (new_cli("Goose", None, &program), "needs the id"),
        (
            new_cli("Goose", Some("no-such"), &program),
            "not an agent CLI",
        ),
        (codex, "only a cli agent"),
        (
            new_with("cline", Some("fast"), None, &program),
            "Cline takes no model",
        ),
        (
            new_with("qwen", None, Some("high"), &program),
            "Qwen Code takes no reasoning effort",
        ),
        (
            with(|agent| agent.args = vec!["--yolo".into()]),
            "only a custom agent",
        ),
    ] {
        let error = fixture.team.add_agent(refused).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains(why), "{}", error.message);
    }
    assert!(fixture.team.agents().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_catalog_agent_keeps_a_typed_model_that_is_one_and_an_effort_it_takes() {
    let fixture = fixture().await;
    let program = script(&fixture.root, "cli", "echo 1.0.0", 0o755);
    for (cli, model, effort) in [
        ("goose", Some("gpt-5.6"), Some("off")),
        ("goose", None, Some("max")),
        ("opencode", Some("openrouter/z-ai/glm-5:free"), Some("deep")),
        ("opencode", Some(" ollama/qwen3 "), None),
        ("opencode", Some(" "), Some(" ")),
        ("deepseek-harness", Some("deepseek-v4-pro"), Some("max")),
        ("cline", None, Some("xhigh")),
    ] {
        let new = new_with(cli, model, effort, &program);
        let agent = fixture.team.add_agent(new).await.unwrap();
        let kept = |text: Option<&str>| {
            let text = text.map(|text| text.trim().to_owned());
            text.filter(|text| !text.is_empty())
        };
        assert_eq!((agent.model, agent.effort), (kept(model), kept(effort)));
    }
    for (cli, model, effort, why) in [
        ("goose", Some("--yolo"), None, "begins with a letter"),
        ("goose", Some("a; id"), None, "begins with a letter"),
        (
            "goose",
            None,
            Some("--yolo"),
            "is not an effort Goose takes",
        ),
        ("goose", None, Some("deep"), "off, low, medium, high, max"),
        ("opencode", None, Some("high"), "only together with a model"),
        (
            "deepseek-harness",
            None,
            Some("high"),
            "only together with a model",
        ),
    ] {
        let new = new_with(cli, model, effort, &program);
        let error = fixture.team.add_agent(new).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains(why), "{}", error.message);
    }
}

#[test]
fn an_effort_of_the_agents_own_model_is_not_taken_to_another() {
    let agent = |kind: &str, cli: Option<&str>| {
        let record = HostAgentRecord {
            id: "a0001".into(),
            name: "Agent".into(),
            kind: kind.into(),
            cli: cli.map(str::to_owned),
            program: "/opt/homebrew/bin/agent".into(),
            args: Vec::new(),
            model: Some("p/own".into()),
            effort: Some("max".into()),
            concurrency: 1,
            version: None,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            codex_home: None,
        };
        Agent::from_record(record).unwrap()
    };
    let (by_model, alike) = (agent("cli", Some("opencode")), agent("cli", Some("goose")));
    let claude = agent("claude_code", None);
    for (agent, model, effort, chosen) in [
        (&by_model, None, None, ("p/own", Some("max"))),
        (&by_model, Some("p/own"), None, ("p/own", Some("max"))),
        (&by_model, Some("p/other"), None, ("p/other", None)),
        (
            &by_model,
            Some("p/other"),
            Some("low"),
            ("p/other", Some("low")),
        ),
        (&by_model, None, Some("low"), ("p/own", Some("low"))),
        (&alike, Some("p/other"), None, ("p/other", None)),
        (&alike, Some("p/own"), None, ("p/own", Some("max"))),
        // The full name of its own model, as it said it, is no other one.
        (&claude, Some("p/own-5-6"), None, ("p/own-5-6", Some("max"))),
    ] {
        let choice = agent.choice(model, effort);
        assert_eq!((choice.model.unwrap(), choice.effort), chosen);
    }
}

#[test]
fn saved_agents_load_only_with_a_cli_this_daemon_knows() {
    let record = |kind: &str, cli: Option<&str>| HostAgentRecord {
        id: "a0001".into(),
        name: "Agent".into(),
        kind: kind.into(),
        cli: cli.map(str::to_owned),
        program: "/opt/homebrew/bin/agent".into(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: None,
        created_at: jiff::Timestamp::UNIX_EPOCH,
        codex_home: None,
    };
    let opencode = Agent::from_record(record("cli", Some("opencode"))).unwrap();
    assert_eq!(opencode.cli.map(|cli| cli.name), Some("OpenCode"));
    assert_eq!(opencode.what(), "opencode");
    assert!(opencode.is_rerun());
    assert_eq!(
        opencode.record(jiff::Timestamp::UNIX_EPOCH),
        record("cli", Some("opencode"))
    );
    let codex = Agent::from_record(record("codex", None)).unwrap();
    assert_eq!((codex.cli, codex.what()), (None, "codex"));
    assert!(!codex.is_rerun());
    for (kind, cli) in [
        ("cli", Some("retired-cli")),
        ("cli", None),
        ("codex", Some("opencode")),
        ("someday", None),
    ] {
        assert_eq!(
            Agent::from_record(record(kind, cli)),
            None,
            "{kind} {cli:?}"
        );
    }
}
