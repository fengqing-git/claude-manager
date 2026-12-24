use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::plugins::account::testing::account_text;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureReady {
    plugin_dir: Option<String>,
    rendezvous: String,
    claimed: bool,
}

#[derive(Deserialize)]
struct Case {
    ready: FixtureReady,
    start: LaunchStart,
    choice: LaunchChoice,
    args: Vec<String>,
}

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

/// What the app's own engine started `claude` with, before 0.1.56 took it out.
fn fixture() -> Fixture {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chat/fixtures/launch.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn starts_claude_with_the_arguments_the_app_did() {
    let fixture = fixture();
    assert!(fixture.cases.len() >= 10);
    for case in fixture.cases {
        let ready = Ready {
            plugin_dir: case.ready.plugin_dir,
            plugin_dirs: Vec::new(),
            rendezvous: case.ready.rendezvous,
            cli: Some("2.1.330".into()),
            marketplace: None,
            claimed: case.ready.claimed,
        };
        assert_eq!(
            claude_args(&ready, &case.start, &case.choice, None),
            case.args,
            "{:?} {:?}",
            case.start,
            case.choice
        );
    }
}

#[test]
fn greets_the_bridge_with_its_token_its_session_and_the_plugin() {
    let line = |claim: Option<&str>| -> serde_json::Value {
        let line = init_line(
            SecretString::from("ab".repeat(32)),
            "cd".repeat(16),
            claim,
            &[],
        )
        .unwrap();
        assert!(
            line.ends_with('\n') && line.matches('\n').count() == 1,
            "one line"
        );
        serde_json::from_str(&line).unwrap()
    };
    let claimed = line(Some("0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b"));
    assert_eq!(claimed["type"], "init");
    assert_eq!(claimed["token"], "ab".repeat(32));
    assert_eq!(claimed["session"], "cd".repeat(16));
    assert_eq!(claimed["claim"], "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b");
    assert!(!claimed["files"].as_object().unwrap().is_empty());
    assert!(claimed.get("accountPlugins").is_none());
    assert!(line(None).get("claim").is_none());
}

#[test]
fn greets_the_bridge_with_the_accounts_plugins_that_fit_in_its_first_line() {
    let small = Arc::new(account_text(
        "weather-helper",
        &[("commands/coach.md", "Coach.\n")],
    ));
    let large = "x".repeat(MAX_INIT_BYTES);
    let large = Arc::new(account_text("big-plugin", &[("commands/big.md", &large)]));
    let line = init_line(
        SecretString::from("ab".repeat(32)),
        "cd".repeat(16),
        None,
        &[large, small],
    )
    .unwrap();
    assert!(line.len() <= MAX_INIT_BYTES);
    let init: Value = serde_json::from_str(&line).unwrap();
    let plugins = init["accountPlugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 1, "the one too large is left out");
    assert_eq!(plugins[0]["commands/coach.md"], "Coach.\n");
    let manifest: Value =
        serde_json::from_str(plugins[0][".claude-plugin/plugin.json"].as_str().unwrap()).unwrap();
    assert_eq!(manifest["name"], "plugin-weather-helper");
}

#[test]
fn loads_the_accounts_plugins_beside_the_apps_own() {
    let ready = Ready {
        plugin_dir: Some("/home/u/.cache/cm/plugin-1".into()),
        plugin_dirs: vec![
            "/home/u/.cache/cm/plugin-2".into(),
            "/home/u/.cache/cm/plugin-3".into(),
        ],
        rendezvous: "/r.json".into(),
        cli: None,
        marketplace: None,
        claimed: false,
    };
    let start = LaunchStart::New {
        session: "33333333-2222-4333-8444-555555555555".into(),
    };
    let args = claude_args(&ready, &start, &LaunchChoice::default(), None);
    assert_eq!(
        args[..7],
        [
            "--plugin-dir",
            "/home/u/.cache/cm/plugin-1",
            "--plugin-dir",
            "/home/u/.cache/cm/plugin-2",
            "--plugin-dir",
            "/home/u/.cache/cm/plugin-3",
            "--settings",
        ]
    );
}

#[test]
fn keeps_what_the_cli_would_read_as_more_off_the_command_line() {
    for refused in ["", "-x", "a b", "a;b", &"a".repeat(101), "é"] {
        assert!(!is_model_name(refused), "{refused:?}");
    }
    for taken in [
        "claude-opus-4-8[1m]",
        "us.anthropic.claude-opus-4-1-20250805-v1:0",
    ] {
        assert!(is_model_name(taken), "{taken}");
    }
    for refused in ["", ".x", "a..b", "a.", "x.lock", "a/b", &"a".repeat(65)] {
        assert!(!is_worktree_name(refused), "{refused:?}");
    }
    assert!(is_worktree_name("feature_1.2-x"));
}

#[test]
fn starts_with_any_level_but_never_with_another_commands_word() {
    let ready = Ready {
        plugin_dir: None,
        plugin_dirs: Vec::new(),
        rendezvous: "/r.json".into(),
        cli: None,
        marketplace: None,
        claimed: false,
    };
    let start = LaunchStart::New {
        session: "33333333-2222-4333-8444-555555555555".into(),
    };
    let level = |effort: &str| {
        let choice = LaunchChoice {
            effort: Some(effort.into()),
            ..LaunchChoice::default()
        };
        let args = claude_args(&ready, &start, &choice, None);
        let at = args.iter().position(|arg| arg == "--effort")?;
        args.get(at + 1).cloned()
    };
    assert_eq!(level("max").as_deref(), Some("max"));
    assert_eq!(level("ultra").as_deref(), Some("ultra"), "of a later day");
    for other in ["auto", "ultracode", "--yolo"] {
        assert_eq!(level(other), None, "{other}");
    }
}

#[test]
fn names_the_mode_that_does_not_ask_as_the_cli_does() {
    let ready = Ready {
        plugin_dir: None,
        plugin_dirs: Vec::new(),
        rendezvous: "/r.json".into(),
        cli: None,
        marketplace: None,
        claimed: false,
    };
    let start = LaunchStart::New {
        session: "33333333-2222-4333-8444-555555555555".into(),
    };
    let given = |mode: PermissionModeId, fallback: Option<PermissionModeId>, flag: &str| {
        let choice = LaunchChoice {
            mode: Some(mode),
            ..LaunchChoice::default()
        };
        let args = claude_args(&ready, &start, &choice, fallback);
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].clone()
    };
    let does_not_ask = PermissionModeId::DontAsk;
    assert_eq!(given(does_not_ask, None, "--permission-mode"), "dontAsk");
    let settings = given(PermissionModeId::Bypass, Some(does_not_ask), "--settings");
    let settings: Value = serde_json::from_str(&settings).unwrap();
    assert_eq!(settings["permissions"]["defaultMode"], "dontAsk");
}

#[test]
fn makes_tokens_of_random_hex() {
    let token = random_hex(32);
    assert_eq!(token.len(), 64);
    assert!(
        token
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    assert_ne!(token, random_hex(32));
}
