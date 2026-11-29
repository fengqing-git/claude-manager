use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::*;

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
#[serde(rename_all = "camelCase")]
struct Init {
    token: String,
    session: String,
    claim: String,
    claimed_sha256: String,
    unclaimed_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    cases: Vec<Case>,
    init: Init,
    program_sha256: String,
}

/// Written by `apps/desktop/src/test/chatLaunchFixtures.test.ts` from the app's own code.
fn fixture() -> Fixture {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chat/fixtures/launch.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn starts_claude_with_the_arguments_the_app_does() {
    let fixture = fixture();
    assert!(fixture.cases.len() >= 10);
    for case in fixture.cases {
        let ready = Ready {
            plugin_dir: case.ready.plugin_dir,
            rendezvous: case.ready.rendezvous,
            cli: Some("2.1.330".into()),
            marketplace: None,
            claimed: case.ready.claimed,
        };
        assert_eq!(
            claude_args(&ready, &case.start, &case.choice),
            case.args,
            "{:?} {:?}",
            case.start,
            case.choice
        );
    }
}

#[test]
fn greets_the_bridge_as_the_app_does() {
    let Init {
        token,
        session,
        claim,
        claimed_sha256,
        unclaimed_sha256,
    } = fixture().init;
    let line = |claim: Option<&str>| {
        init_line(SecretString::from(token.clone()), session.clone(), claim).unwrap()
    };
    assert_eq!(sha256(&line(Some(&claim))), claimed_sha256);
    assert_eq!(sha256(&line(None)), unclaimed_sha256);
    let program = cm_chat::wire::encode_source(super::super::guest::bridge_source()).unwrap();
    assert_eq!(sha256(&program), fixture().program_sha256);
}

#[test]
fn keeps_what_the_cli_would_read_as_more_off_the_command_line() {
    for refused in ["", "-x", "a b", "a;b", &"a".repeat(101), "é"] {
        assert!(!is_model_name(refused), "{refused:?}");
    }
    assert!(is_model_name("claude-opus-4-8[1m]"));
    for refused in ["", ".x", "a..b", "a.", "x.lock", "a/b", &"a".repeat(65)] {
        assert!(!is_worktree_name(refused), "{refused:?}");
    }
    assert!(is_worktree_name("feature_1.2-x"));
    assert!(!is_effort("turbo") && is_effort("xhigh"));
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
