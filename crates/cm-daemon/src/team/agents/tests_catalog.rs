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
        (with(|agent| agent.model = Some("fast".into())), "own model"),
        (
            with(|agent| agent.effort = Some("high".into())),
            "own reasoning effort",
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
