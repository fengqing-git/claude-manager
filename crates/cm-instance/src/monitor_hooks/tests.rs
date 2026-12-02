use std::path::Path;
use std::process::Command;

use super::line::{parse_line, parse_output};
use super::marketplace::{self, MarketplaceState};
use super::*;

const SECRET: &str = "SECRET-PROMPT-DO-NOT-KEEP";
const TOOL_SECRET: &str = "/home/george/secret-file.txt";
const TRANSCRIPT: &str = "/home/george/.claude/projects/x/transcript-secret.jsonl";

/// Loads `source` as a module and runs `body` with it as `module`, in `folder`.
pub(super) fn python(source: &str, folder: &Path, body: &str) -> String {
    let script = folder.join("module_under_test.py");
    std::fs::write(&script, source).unwrap();
    let harness = format!(
        "import importlib.util, json, os, sys\n\
         spec = importlib.util.spec_from_file_location('module_under_test', sys.argv[1])\n\
         module = importlib.util.module_from_spec(spec)\n\
         spec.loader.exec_module(module)\n\
         folder = sys.argv[2]\n{body}\n"
    );
    let output = cm_platform::std_child_output(
        Command::new("python3")
            .arg("-I")
            .arg("-c")
            .arg(harness)
            .arg(&script)
            .arg(folder),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// What the hook records for `events` (JSON objects), each given to it as Claude Code would.
fn hook_lines(events: &[serde_json::Value]) -> Vec<String> {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let inputs = folder.path().join("inputs.json");
    let encoded: Vec<String> = events.iter().map(|event| event.to_string()).collect();
    std::fs::write(&inputs, serde_json::to_string(&encoded).unwrap()).unwrap();
    python(
        MONITOR_HOOK,
        folder.path(),
        "home = os.path.join(folder, 'home')\n\
         for index, text in enumerate(json.load(open(os.path.join(folder, 'inputs.json')))):\n\
         \x20   module.run(text.encode(), False, home, 1_800_000_000_000 + index)\n",
    );
    let file = home.join(".local/state/claude-manager/monitor-events.jsonl");
    match std::fs::read_to_string(file) {
        Ok(text) => text.lines().map(str::to_owned).collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("{error}"),
    }
}

/// A line the hook or `cm` could have written about a Claude Code event.
fn hook(text: &str) -> HookLine {
    match parse_line(text) {
        Some(MonitorLine::Hook(line)) => line,
        other => panic!("{text}: {other:?}"),
    }
}

fn event(name: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut event = serde_json::json!({
        "session_id": "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90",
        "transcript_path": TRANSCRIPT,
        "cwd": "/Users/george/Projects/my-app/src",
        "permission_mode": "default",
        "hook_event_name": name,
        "prompt_id": "550e8400-e29b-41d4-a716-446655440000",
    });
    for (key, value) in extra.as_object().unwrap() {
        event[key] = value.clone();
    }
    event
}

#[test]
fn the_settings_hold_hooks_that_run_the_hook_and_enable_cm() {
    let settings: serde_json::Value = serde_json::from_str(&settings()).unwrap();
    let mut keys: Vec<&String> = settings.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "enabledPlugins",
            "extraKnownMarketplaces",
            "hooks",
            "parentSettingsBehavior"
        ]
    );
    assert_eq!(
        settings["parentSettingsBehavior"], "merge",
        "Claude Desktop's own policy for its sessions stays"
    );
    assert_eq!(
        settings["extraKnownMarketplaces"],
        serde_json::json!({
            "claude-manager": {
                "source": { "source": "directory", "path": "/usr/local/share/cm/marketplace" },
            },
        })
    );
    assert_eq!(
        settings["enabledPlugins"],
        serde_json::json!({ "cm@claude-manager": true })
    );
    let hooks = settings["hooks"].as_object().unwrap();
    assert_eq!(hooks.len(), 10);
    for (event, groups) in hooks {
        let groups = groups.as_array().unwrap();
        assert_eq!(groups.len(), 1, "{event}");
        assert!(
            groups[0].get("matcher").is_none(),
            "{event} matches everything"
        );
        let handler = &groups[0]["hooks"][0];
        assert_eq!(handler["type"], "command");
        assert_eq!(handler["command"], COMMAND);
        let is_in_step = matches!(event.as_str(), "SessionStart" | "SessionEnd");
        assert_eq!(handler.get("async").is_none(), is_in_step, "{event}");
        assert!(handler["timeout"].as_u64().unwrap() <= 5);
    }
}

fn present(content: &str) -> RootFile {
    RootFile::Present {
        sha256: digest(content),
    }
}

#[test]
fn installed_files_are_recognised_by_their_contents() {
    let installed = MonitorHooksStatus {
        hook: present(MONITOR_HOOK),
        settings: present(&settings()),
        marketplace: None,
        account: ClaudeSignIn::Unknown,
    };
    assert!(installed.is_installed());
    assert!(!installed.is_absent());
    let changed = MonitorHooksStatus {
        settings: RootFile::Present {
            sha256: "0".repeat(64),
        },
        ..installed.clone()
    };
    assert!(!changed.is_installed());
    let unsafe_hook = MonitorHooksStatus {
        hook: RootFile::Unsafe,
        ..installed
    };
    assert!(!unsafe_hook.is_installed());
    let answer: MonitorHooksStatus = serde_json::from_str(
        r#"{"hook":{"state":"missing"},"settings":{"state":"missing"},"account":{"state":"signedIn","email":"a@example.com"}}"#,
    )
    .unwrap();
    assert!(answer.is_absent());
    assert_eq!(
        answer.marketplace, None,
        "from a helper before the folder's digest"
    );
    assert_eq!(
        answer.account,
        ClaudeSignIn::SignedIn {
            email: "a@example.com".into()
        }
    );
}

#[test]
fn files_an_earlier_version_wrote_are_an_update_not_a_change() {
    let earlier = MonitorHooksVersion {
        hook: digest("an earlier hook"),
        settings: digest("earlier settings"),
    };
    let status = |hook: RootFile, settings: RootFile| MonitorHooksStatus {
        hook,
        settings,
        marketplace: None,
        account: ClaudeSignIn::Unknown,
    };
    let old = status(present("an earlier hook"), present("earlier settings"));
    assert!(!old.is_installed());
    assert!(old.is_update_from(&earlier));
    let half = status(present(MONITOR_HOOK), present("earlier settings"));
    assert!(half.is_update_from(&earlier), "an update cut short halfway");
    for changed in [
        status(present("someone's hook"), present("earlier settings")),
        status(present("an earlier hook"), RootFile::Missing),
        status(RootFile::Unsafe, present(&settings())),
    ] {
        assert!(!changed.is_update_from(&earlier), "{changed:?}");
    }
    let current = MonitorHooksVersion::current();
    assert!(status(present(MONITOR_HOOK), present(&settings())).is_update_from(&current));
    let saved = serde_json::to_value(&current).unwrap();
    assert_eq!(saved["hook"], digest(MONITOR_HOOK));
    assert_eq!(
        serde_json::from_value::<MonitorHooksVersion>(saved).unwrap(),
        current
    );
}

#[test]
fn hook_lines_are_checked_strictly() {
    let line = hook(
        r#"{"v":1,"event":"PreToolUse","session":"abc-123","project":"my-app","kind":"editing","at":1800000000000}"#,
    );
    assert_eq!(line.source, LineSource::Hook);
    assert_eq!(line.event, HookEvent::PreToolUse);
    assert_eq!(line.session, "abc-123");
    assert_eq!(line.project.as_deref(), Some("my-app"));
    assert_eq!(line.kind, Some(HookKind::Editing));
    assert_eq!(line.at_ms, 1_800_000_000_000);
    assert_eq!(
        line.account,
        SessionAccount::Unsaid,
        "an earlier version's line"
    );
    let own = hook(
        r#"{"v":2,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":null}"#,
    );
    assert_eq!(own.account, SessionAccount::Own);
    let desktop = hook(
        r#"{"v":2,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":"a@example.com"}"#,
    );
    assert_eq!(
        desktop.account,
        SessionAccount::Desktop("a@example.com".into())
    );
    let long_session = "a".repeat(65);
    let odd =
        hook(r#"{"v":1,"event":"Stop","session":"a","project":"a/b\u0007\\","kind":null,"at":1}"#);
    assert_eq!(
        odd.project.as_deref(),
        Some("a/b\u{7}\\"),
        "kept for the daemon to clean up"
    );
    let huge = format!(
        r#"{{"v":1,"event":"Stop","session":"a","project":"{}","kind":null,"at":1}}"#,
        "p".repeat(1025)
    );
    assert_eq!(hook(&huge).project, None);
    for bad in [
        r#"{"v":3,"event":"Stop","session":"a","project":null,"kind":null,"at":1}"#.to_owned(),
        r#"{"v":0,"event":"Stop","session":"a","project":null,"kind":null,"at":1}"#.to_owned(),
        r#"{"v":1,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":"a@example.com"}"#
            .to_owned(),
        r#"{"v":2,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":"nobody"}"#
            .to_owned(),
        r#"{"v":2,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":7}"#
            .to_owned(),
        format!(
            r#"{{"v":2,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"desktop":"{}@example.com"}}"#,
            "a".repeat(250)
        ),
        r#"{"v":1,"event":"Stop","session":"a","project":null,"kind":null,"at":1,"prompt":"x"}"#
            .to_owned(),
        r#"{"v":1,"event":"Nope","session":"a","project":null,"kind":null,"at":1}"#.to_owned(),
        r#"{"v":1,"event":"Stop","session":"a b","project":null,"kind":null,"at":1}"#.to_owned(),
        r#"{"v":1,"event":"Stop","session":"","project":null,"kind":null,"at":1}"#.to_owned(),
        format!(
            r#"{{"v":1,"event":"Stop","session":"{long_session}","project":null,"kind":null,"at":1}}"#
        ),
        r#"{"v":1,"event":"Stop","session":"a","project":null,"kind":"sleeping","at":1}"#
            .to_owned(),
        r#"{"v":1,"event":"Stop","session":"a","project":null,"kind":null,"at":0}"#.to_owned(),
        r#"{"v":1,"src":"hook","event":"Stop","session":"a","project":null,"kind":null,"at":1}"#
            .to_owned(),
        r#"{"v":1,"src":"CM","event":"Stop","session":"a","project":null,"kind":null,"at":1}"#
            .to_owned(),
        "not json".to_owned(),
    ] {
        assert_eq!(parse_line(&bad), None, "{bad}");
    }
}

fn usage(text: &str) -> UsageLine {
    match parse_line(text) {
        Some(MonitorLine::Usage(line)) => line,
        other => panic!("{text}: {other:?}"),
    }
}

const USAGE: &str = r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1800000000000,"limits":[{"kind":"five_hour","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"},{"kind":"seven_day","percentUsed":7.5,"resetsAt":"2026-11-20T02:00:00.000Z"}],"requests":1,"costUsd":0.37}"#;

#[test]
fn cm_writes_hook_lines_marked_as_its_own() {
    let line = hook(
        r#"{"v":1,"src":"cm","event":"PreToolUse","session":"abc-123","project":"my-app","kind":"editing","at":5}"#,
    );
    assert_eq!(line.source, LineSource::Cm);
    assert_eq!(line.event, HookEvent::PreToolUse);
    assert_eq!(line.kind, Some(HookKind::Editing));
    let parsed = parse_line(r#"{"v":1,"src":"cm","event":"Stop","session":"s","at":9}"#).unwrap();
    assert_eq!(parsed.source(), LineSource::Cm);
    assert_eq!((parsed.session(), parsed.at_ms()), ("s", 9));
    assert_eq!(parsed.account(), &SessionAccount::Unsaid);
    for (version, desktop, account) in [
        (2, "null", SessionAccount::Own),
        (
            2,
            r#""a@example.com""#,
            SessionAccount::Desktop("a@example.com".into()),
        ),
    ] {
        let text = USAGE.replace(
            r#"{"v":1,"#,
            &format!(r#"{{"v":{version},"desktop":{desktop},"#),
        );
        assert_eq!(usage(&text).account, account);
    }
}

#[test]
fn usage_lines_become_typed_values() {
    let line = usage(USAGE);
    assert_eq!(
        line,
        UsageLine {
            session: "s-1".into(),
            at_ms: 1_800_000_000_000,
            account: SessionAccount::Unsaid,
            limits: vec![
                UsageLimit {
                    kind: "five_hour".into(),
                    percent_used: 42.0,
                    resets_at: Some("2026-11-15T10:00:00Z".into()),
                },
                UsageLimit {
                    kind: "seven_day".into(),
                    percent_used: 7.5,
                    resets_at: Some("2026-11-20T02:00:00.000Z".into()),
                },
            ],
            requests: 1,
            cost_usd: Some(0.37),
        }
    );
    let parsed = parse_line(USAGE).unwrap();
    assert_eq!(parsed.source(), LineSource::Cm);
    assert_eq!(parsed.session(), "s-1");
    let snapshot = usage(
        r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":[{"kind":"spend_limit","percentUsed":104.5},{"kind":"seven_day","percentUsed":0,"resetsAt":null}],"requests":0,"costUsd":null}"#,
    );
    assert_eq!(snapshot.requests, 0);
    assert_eq!(snapshot.cost_usd, None);
    assert_eq!(snapshot.limits[0].percent_used, 104.5);
    assert!(
        snapshot
            .limits
            .iter()
            .all(|limit| limit.resets_at.is_none())
    );
    let empty = usage(
        r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":[],"requests":1}"#,
    );
    assert_eq!((empty.limits.len(), empty.cost_usd), (0, None));
    for resets_at in [
        "2026-11-15T10:00:00+08:00",
        "2026-11-15T10:00:00-0500",
        "2026-11-15T10:00:00.123456789Z",
    ] {
        let text = USAGE.replace("2026-11-15T10:00:00Z", resets_at);
        assert_eq!(usage(&text).limits[0].resets_at.as_deref(), Some(resets_at));
    }
}

#[test]
fn the_largest_usage_line_cm_can_write_fits() {
    let limits: Vec<serde_json::Value> = (0..8)
        .map(|index| {
            serde_json::json!({
                "kind": format!("{index}{}", "k".repeat(63)),
                "percentUsed": 9999.9,
                "resetsAt": "2026-11-15T10:00:00.123456789+08:00",
            })
        })
        .collect();
    let text = serde_json::json!({
        "v": 2, "src": "cm", "event": "Usage", "session": "s".repeat(64), "at": 1_800_000_000_000_i64,
        "limits": limits, "requests": 100, "costUsd": 99_999.999_999,
        "desktop": format!("{}@example.com", "a".repeat(242)),
    })
    .to_string();
    assert!(text.len() <= 2048, "{}", text.len());
    assert_eq!(usage(&text).limits.len(), 8);
}

#[test]
fn usage_lines_are_checked_strictly() {
    let limit = r#"{"kind":"five_hour","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"}"#;
    let line = |limits: &str, rest: &str| {
        format!(
            r#"{{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":[{limits}],{rest}}}"#
        )
    };
    let with_rest = |rest: &str| line(limit, rest);
    let bad = vec![
        USAGE.replace(r#""src":"cm","#, ""),
        USAGE.replace(r#""src":"cm""#, r#""src":"hook""#),
        USAGE.replace(r#""event":"Usage""#, r#""event":"Stop""#),
        USAGE.replace(r#""v":1"#, r#""v":3"#),
        USAGE.replace(r#""v":1"#, r#""v":1,"desktop":"a@example.com""#),
        USAGE.replace(r#""v":1"#, r#""v":2,"desktop":"nobody""#),
        USAGE.replace(r#""at":1800000000000"#, r#""at":0"#),
        USAGE.replace(r#""session":"s-1""#, r#""session":"s 1""#),
        USAGE.replace(r#""requests":1"#, r#""requests":1,"project":"my-app""#),
        USAGE.replace(r#""requests":1"#, r#""requests":1,"requests":1"#),
        with_rest(r#""costUsd":0.37"#),
        with_rest(r#""requests":101,"costUsd":0.37"#),
        with_rest(r#""requests":-1,"costUsd":0.37"#),
        with_rest(r#""requests":1.5,"costUsd":0.37"#),
        with_rest(r#""requests":1,"costUsd":-0.01"#),
        with_rest(r#""requests":1,"costUsd":100001"#),
        with_rest(r#""requests":1,"costUsd":"0.37""#),
        r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"requests":1}"#.to_owned(),
        r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":{},"requests":1}"#
            .to_owned(),
        r#"{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":null,"requests":1}"#
            .to_owned(),
        format!("{}{}", USAGE, " ".repeat(2049 - USAGE.len())),
    ];
    for text in &bad {
        assert_eq!(parse_line(text), None, "{text}");
    }
    let Some(FollowOutput::Line { line, .. }) = parse_output(&format!("L 3 400 {USAGE}")) else {
        panic!("a line");
    };
    assert_eq!(line, Some(MonitorLine::Usage(usage(USAGE))));
}

#[test]
fn a_limit_that_breaks_a_rule_costs_only_itself() {
    let good = r#"{"kind":"seven_day","percentUsed":7.5}"#;
    let line = |limits: &[&str]| {
        format!(
            r#"{{"v":1,"src":"cm","event":"Usage","session":"s-1","at":1,"limits":[{}],"requests":1,"costUsd":0.37}}"#,
            limits.join(",")
        )
    };
    let kinds = |text: &str| {
        let line = usage(text);
        assert_eq!((line.requests, line.cost_usd), (1, Some(0.37)), "{text}");
        line.limits
            .into_iter()
            .map(|limit| limit.kind)
            .collect::<Vec<_>>()
    };
    let mut broken = vec![
        r#"{"kind":"five_hour","percentUsed":42,"label":"5h"}"#.to_owned(),
        r#"{"kind":"","percentUsed":42}"#.to_owned(),
        r#"{"kind":"five hour","percentUsed":42}"#.to_owned(),
        format!(r#"{{"kind":"{}","percentUsed":42}}"#, "k".repeat(65)),
        r#"{"kind":"five_hour","percentUsed":-1}"#.to_owned(),
        r#"{"kind":"five_hour","percentUsed":10001}"#.to_owned(),
        r#"{"kind":"five_hour","percentUsed":"42"}"#.to_owned(),
        r#"{"kind":"five_hour"}"#.to_owned(),
        r#"{"percentUsed":42}"#.to_owned(),
        r#"{"kind":"five_hour","percentUsed":42,"resetsAt":1800000000}"#.to_owned(),
        "null".to_owned(),
        "42".to_owned(),
        r#""five_hour""#.to_owned(),
        "[]".to_owned(),
    ];
    for resets_at in [
        "tomorrow",
        "2026-11-15 10:00:00Z",
        "2026-11-15T10:00:00",
        "2026-11-15T10:00:00.Z",
        "2026-11-15T10:00:00.1234567890Z",
        "2026-11-15T10:00:00+8:00",
        "2026-11-15T10:00:00z",
        "２026-11-15T10:00:00Z",
    ] {
        broken.push(format!(
            r#"{{"kind":"five_hour","percentUsed":42,"resetsAt":"{resets_at}"}}"#
        ));
    }
    for limit in &broken {
        assert_eq!(kinds(&line(&[limit, good])), ["seven_day"], "{limit}");
        assert_eq!(kinds(&line(&[good, limit])), ["seven_day"], "{limit}");
        assert!(kinds(&line(&[limit])).is_empty(), "{limit}");
    }

    // A kind given twice is kept the first time it is valid.
    let first = r#"{"kind":"five_hour","percentUsed":42}"#;
    let again = r#"{"kind":"five_hour","percentUsed":50}"#;
    let text = line(&[first, again, good]);
    assert_eq!(kinds(&text), ["five_hour", "seven_day"]);
    assert_eq!(usage(&text).limits[0].percent_used, 42.0);
    let text = line(&[r#"{"kind":"five_hour","percentUsed":-1}"#, again]);
    assert_eq!(usage(&text).limits[0].percent_used, 50.0);

    // At most eight, the first ones that are valid.
    let many: Vec<String> = (0..10)
        .map(|index| format!(r#"{{"kind":"k{index}","percentUsed":1}}"#))
        .collect();
    let mut limits: Vec<&str> = vec!["null"];
    limits.extend(many.iter().map(String::as_str));
    assert_eq!(
        kinds(&line(&limits)),
        ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7"]
    );
}

fn refusal(text: &str) -> RefusalLine {
    match parse_line(text) {
        Some(MonitorLine::Refusal(line)) => line,
        other => panic!("{text}: {other:?}"),
    }
}

const REFUSED: &str = r#"{"v":2,"src":"cm","event":"Refusal","session":"s-1","project":"shop","category":"cyber","at":1800000000000,"desktop":null}"#;
const SWITCHED: &str = r#"{"v":2,"src":"cm","event":"AutoModelSwitch","session":"s-1","project":"shop","at":1800000000000,"desktop":null}"#;

#[test]
fn refusal_lines_become_typed_values() {
    assert_eq!(
        refusal(REFUSED),
        RefusalLine {
            session: "s-1".into(),
            project: Some("shop".into()),
            signal: RefusalSignal::Refused {
                category: Some("cyber".into()),
            },
            at_ms: 1_800_000_000_000,
            account: SessionAccount::Own,
        }
    );
    let parsed = parse_line(REFUSED).unwrap();
    assert_eq!(parsed.source(), LineSource::Cm);
    assert_eq!(
        (parsed.session(), parsed.at_ms()),
        ("s-1", 1_800_000_000_000)
    );
    assert_eq!(
        refusal(SWITCHED),
        RefusalLine {
            session: "s-1".into(),
            project: Some("shop".into()),
            signal: RefusalSignal::Suspected,
            at_ms: 1_800_000_000_000,
            account: SessionAccount::Own,
        }
    );
    let home = refusal(&REFUSED.replace(r#""shop""#, "null"));
    assert_eq!(home.project, None);
    let huge = REFUSED.replace("shop", &"p".repeat(1025));
    assert_eq!(refusal(&huge).project, None, "costs the name, not the line");
    let none = refusal(&REFUSED.replace(r#""cyber""#, "null"));
    assert_eq!(none.signal, RefusalSignal::Refused { category: None });
    let longest = format!("{}{}", "c".repeat(63), "9");
    for kept in ["cyber", "0", "a.b_c-d", "bio_2", longest.as_str()] {
        let text = REFUSED.replace("cyber", kept);
        assert_eq!(
            refusal(&text).signal,
            RefusalSignal::Refused {
                category: Some(kept.to_owned())
            },
            "{kept}"
        );
    }
    let too_long = "c".repeat(65);
    for odd in [
        "",
        "Cyber",
        "cyber ",
        " cyber",
        "_cyber",
        "-cyber",
        ".cyber",
        "cy ber",
        "cyber/x",
        "cyber\\n",
        "cyber\\u0000",
        "c\\u00e9",
        too_long.as_str(),
    ] {
        let text = REFUSED.replace("cyber", odd);
        assert_eq!(
            refusal(&text).signal,
            RefusalSignal::Refused { category: None },
            "only the category goes: {odd:?}"
        );
    }
}

#[test]
fn refusal_lines_say_whose_session_they_are_about_as_any_line_does() {
    for line in [REFUSED, SWITCHED] {
        assert_eq!(parse_line(line).unwrap().account(), &SessionAccount::Own);
        let desktop = line.replace(r#""desktop":null"#, r#""desktop":"a@example.com""#);
        assert_eq!(
            parse_line(&desktop).unwrap().account(),
            &SessionAccount::Desktop("a@example.com".into())
        );
        let unsaid = line
            .replace(r#""v":2"#, r#""v":1"#)
            .replace(r#","desktop":null"#, "");
        assert_eq!(
            parse_line(&unsaid).unwrap().account(),
            &SessionAccount::Unsaid
        );
        let one_naming = desktop.replace(r#""v":2"#, r#""v":1"#);
        assert_eq!(parse_line(&one_naming), None, "version 1 never says");
        for odd in [r#""nobody""#, r#""two words@example.com""#, "7"] {
            let text = line.replace(r#""desktop":null"#, &format!(r#""desktop":{odd}"#));
            assert_eq!(parse_line(&text), None, "{text}");
        }
    }
}

#[test]
fn refusal_lines_are_checked_strictly() {
    let bad = vec![
        REFUSED.replace(r#""src":"cm","#, ""),
        REFUSED.replace(r#""src":"cm""#, r#""src":"hook""#),
        REFUSED.replace(r#""v":2"#, r#""v":3"#),
        REFUSED.replace(r#""at":1800000000000"#, r#""at":0"#),
        REFUSED.replace(r#""session":"s-1""#, r#""session":"s 1""#),
        REFUSED.replace(r#""session":"s-1""#, r#""session":"""#),
        REFUSED.replace(r#""event":"Refusal""#, r#""event":"Refused""#),
        REFUSED.replace(r#""event":"Refusal""#, r#""event":"refusal""#),
        // The API's explanation, or anything else, has no place in a line.
        REFUSED.replace(
            r#""category""#,
            r#""explanation":"Asked for malware.","category""#,
        ),
        REFUSED.replace(r#""category":"cyber""#, r#""category":"cyber","kind":null"#),
        REFUSED.replace(
            r#""category":"cyber""#,
            r#""category":"cyber","category":"bio""#,
        ),
        REFUSED.replace(r#""category":"cyber","#, ""),
        REFUSED.replace(r#""cyber""#, "42"),
        REFUSED.replace(r#""cyber""#, r#"["cyber"]"#),
        REFUSED.replace(r#""cyber""#, r#"{"name":"cyber"}"#),
        REFUSED.replace(r#""shop""#, "7"),
        SWITCHED.replace(r#""at""#, r#""category":null,"at""#),
        SWITCHED.replace(r#""at""#, r#""category":"cyber","at""#),
        SWITCHED.replace(r#""at""#, r#""source":"auto","at""#),
        SWITCHED.replace(r#""src":"cm","#, ""),
        SWITCHED.replace(
            r#""event":"AutoModelSwitch""#,
            r#""event":"PostModelSwitch""#,
        ),
        format!("{}{}", REFUSED, " ".repeat(2049 - REFUSED.len())),
    ];
    for text in &bad {
        assert_eq!(parse_line(text), None, "{text}");
    }
    let Some(FollowOutput::Line { line, .. }) = parse_output(&format!("L 3 400 {REFUSED}")) else {
        panic!("a line");
    };
    assert_eq!(line, Some(MonitorLine::Refusal(refusal(REFUSED))));
}

#[test]
fn the_largest_refusal_line_cm_can_write_fits() {
    let text = serde_json::json!({
        "v": 2, "src": "cm", "event": "Refusal", "session": "s".repeat(64),
        // `cm` writes a folder name of 128 characters at most, each at most `\uXXXX\uXXXX`.
        "project": "\u{1F600}".repeat(128), "category": "c".repeat(64), "at": 1_800_000_000_000_i64,
        "desktop": "d".repeat(242) + "@example.com",
    });
    // As `cm` spells what isn't ASCII: each UTF-16 unit as `\uXXXX`.
    let escaped: String = '\u{1F600}'
        .encode_utf16(&mut [0; 2])
        .iter()
        .map(|unit| format!("\\u{unit:04x}"))
        .collect();
    let ascii = serde_json::to_string(&text)
        .unwrap()
        .replace('\u{1F600}', &escaped);
    assert!(ascii.is_ascii() && ascii.len() <= 2048, "{}", ascii.len());
    let line = refusal(&ascii);
    assert_eq!(line.project.map(|name| name.chars().count()), Some(128));
    assert!(matches!(
        line.signal,
        RefusalSignal::Refused { category: Some(_) }
    ));
}

/// The helper with its root paths moved into `folder/root` and its files given to this user.
const IN_FOLDER: &str = r#"
import io
paths = [module.HOOK, module.SETTINGS, module.MARKER, module.MARKETPLACE]
root = os.path.join(folder, 'root')
os.makedirs(root)
module.OWNER = (os.getuid(), os.getgid())
for name in ('HOOK', 'SETTINGS', 'MARKER', 'MARKETPLACE'):
    setattr(module, name, root + getattr(module, name))
module.OWN_FOLDERS = tuple(root + path for path in module.OWN_FOLDERS)
module.EMPTIED_FOLDERS = tuple(root + path for path in module.EMPTIED_FOLDERS)

def run(operation, given=b''):
    stdin, stdout = sys.stdin, sys.stdout
    sys.stdin, sys.stdout = io.TextIOWrapper(io.BytesIO(given)), io.StringIO()
    try:
        code = module.main([operation])
        return code, sys.stdout.getvalue()
    finally:
        sys.stdin, sys.stdout = stdin, stdout

def mode(path):
    return oct(os.lstat(path).st_mode & 0o7777)

def read(path):
    with open(path, 'rb') as file:
        return file.read().decode()
"#;

fn helper_in_folder(body: &str) -> String {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("request.json"),
        install_request().to_string(),
    )
    .unwrap();
    python(HELPER, folder.path(), &format!("{IN_FOLDER}\n{body}"))
}

#[test]
fn installing_marks_the_seat_and_enables_cm_from_its_folder() {
    let output = helper_in_folder(
        r#"
request = open(os.path.join(folder, 'request.json'), 'rb').read()
first = run('install', request)
second = run('install', request)
marker_folder = os.path.dirname(module.MARKER)
print(json.dumps([paths, first, second, read(module.MARKER), mode(module.MARKER),
    mode(marker_folder), read(module.SETTINGS), mode(module.SETTINGS), mode(module.HOOK),
    read(module.HOOK), sorted(os.listdir(os.path.dirname(module.MARKETPLACE))),
    read(module.MARKETPLACE + '/cm/hooks/hooks.json'),
    read(module.MARKETPLACE + '/.claude-plugin/marketplace.json')]))
"#,
    );
    let values: Vec<serde_json::Value> = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(
        values[0],
        serde_json::json!([
            "/usr/local/libexec/cm/monitor-hook",
            "/etc/claude-code/managed-settings.d/50-claude-manager-monitoring.json",
            "/etc/claude-manager/monitored",
            marketplace::PATH,
        ])
    );
    let answer = |value: &serde_json::Value| -> (i64, String) {
        serde_json::from_value(value.clone()).unwrap()
    };
    let (code, first) = answer(&values[1]);
    assert_eq!(code, 0);
    assert_eq!(
        first,
        "{\"state\":\"installed\",\"marketplace\":\"installed\"}\n"
    );
    assert!(expect_state(&first, "installed", "installing").is_ok());
    assert_eq!(marketplace_state(&first), Some(MarketplaceState::Installed));
    let (_, second) = answer(&values[2]);
    assert_eq!(marketplace_state(&second), Some(MarketplaceState::Current));
    assert_eq!(values[3], "{\"v\":1}");
    assert_eq!((&values[4], &values[5]), (&"0o644".into(), &"0o755".into()));
    assert_eq!(values[6], settings());
    assert_eq!((&values[7], &values[8]), (&"0o644".into(), &"0o755".into()));
    assert_eq!(values[9], MONITOR_HOOK);
    assert_eq!(
        values[10],
        serde_json::json!([".lock", "marketplace", "marketplace.digest"])
    );
    assert_eq!(values[11], marketplace::tree()["cm/hooks/hooks.json"]);
    assert_eq!(values[12], marketplace::MANIFEST);
}

#[test]
fn the_status_reports_the_plugin_folder_by_the_digest_this_version_expects() {
    let output = helper_in_folder(
        r#"
module.home = lambda: folder
request = open(os.path.join(folder, 'request.json'), 'rb').read()
def status():
    code, printed = run('status')
    assert code == 0, printed
    return json.loads(printed)['marketplace']
answers = [status()]
run('install', request)
answers.append(status())
with open(os.path.join(module.MARKETPLACE, 'cm', 'hooks', 'hooks.json'), 'a') as file:
    file.write(' ')
answers.append(status())
os.chmod(os.path.join(module.MARKETPLACE, 'cm', 'hooks', 'hooks.json'), 0o664)
answers.append(status())
run('install', request)
real = module.MARKETPLACE + '.real'
os.rename(module.MARKETPLACE, real)
os.symlink(real, module.MARKETPLACE)
answers.append(status())
os.unlink(module.MARKETPLACE)
os.rename(real, module.MARKETPLACE)
print(json.dumps([answers, run('status')[1]]))
"#,
    );
    let (answers, whole): (Vec<Option<String>>, String) =
        serde_json::from_str(output.trim()).unwrap();
    let [missing, installed, changed, writable, linked] = &answers[..] else {
        panic!("{answers:?}");
    };
    assert_eq!(*missing, None);
    assert_eq!(installed.as_deref(), Some(marketplace::digest().as_str()));
    let changed = changed
        .as_deref()
        .expect("a changed folder still has a digest");
    assert_ne!(changed, marketplace::digest());
    assert_eq!(*writable, None, "not as an install leaves it");
    assert_eq!(*linked, None, "a link is never followed");
    let status: MonitorHooksStatus = serde_json::from_str(whole.trim()).unwrap();
    assert!(status.has_current_plugin());
    assert_eq!(status.account, ClaudeSignIn::SignedOut);
    assert!(
        !whole.contains("desktopEmail"),
        "Claude Desktop recorded nothing"
    );
}

/// What the helper's `status` answers with these files in the home folder, and the CLI's
/// `auth status` saying `is_signed_in`.
fn status_of(
    claude_json: Option<&str>,
    credentials: Option<&str>,
    desktop: Option<&str>,
    is_signed_in: bool,
) -> ClaudeSignIn {
    let files = serde_json::json!({
        ".claude.json": claude_json,
        ".claude/.credentials.json": credentials,
        ".local/state/claude-manager/desktop-account.json": desktop,
        ".local/bin/claude": format!(
            "#!/bin/sh\n[ \"$*\" = 'auth status --json' ] || exit 1\n\
             echo '{{\"loggedIn\": {is_signed_in}}}'\n"
        ),
    });
    let output = helper_in_folder(&format!(
        "module.home = lambda: folder\n\
         for path, text in json.loads({:?}).items():\n\
         \x20   if text is not None:\n\
         \x20       path = os.path.join(folder, path)\n\
         \x20       os.makedirs(os.path.dirname(path), exist_ok=True)\n\
         \x20       open(path, 'w').write(text)\n\
         \x20       os.chmod(path, 0o755)\n\
         print(run('status')[1], end='')",
        files.to_string()
    ));
    serde_json::from_str::<MonitorHooksStatus>(output.trim())
        .unwrap()
        .account
}

#[test]
fn the_status_names_claude_desktops_account_where_claude_code_has_no_sign_in() {
    let named = |email: &str| ClaudeSignIn::SignedIn {
        email: email.to_owned(),
    };
    let account = r#"{"oauthAccount": {"emailAddress": "cli@example.com"}}"#;
    let stored = r#"{"claudeAiOauth": {"accessToken": "x", "refreshToken": "y"}}"#;
    let desktop = r#"{"v": 1, "email": "desktop@example.com", "at": 1}"#;
    let (cli, seat) = (named("cli@example.com"), named("desktop@example.com"));
    for (claude_json, credentials, record, is_signed_in, expected) in [
        (Some(account), None, None, false, cli.clone()),
        (None, None, None, false, ClaudeSignIn::SignedOut),
        (
            Some(account),
            Some(stored),
            Some(desktop),
            false,
            cli.clone(),
        ),
        (Some(account), None, Some(desktop), true, cli),
        (Some(account), None, Some(desktop), false, seat.clone()),
        (None, None, Some(desktop), false, seat),
        (Some("{"), None, Some(desktop), false, ClaudeSignIn::Unknown),
        (Some("{}"), None, Some("{}"), false, ClaudeSignIn::SignedOut),
    ] {
        assert_eq!(
            status_of(claude_json, credentials, record, is_signed_in),
            expected,
            "{claude_json:?} {credentials:?} {record:?} {is_signed_in}"
        );
    }
}

#[test]
fn the_plugin_digest_is_the_one_the_helper_makes() {
    let output = helper_in_folder(
        r#"
request = json.load(open(os.path.join(folder, 'request.json')))
tree = module.marketplace_tree(request['marketplace'])
print(json.dumps(module.entries_digest(module.tree_entries(tree))))
"#,
    );
    let theirs: String = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(theirs, marketplace::digest());
    assert_eq!(theirs, MonitorHooksStatus::current_plugin());
    let known = std::collections::BTreeMap::from([("a/b".to_owned(), "x")]);
    // The vector `bridge.py`'s own tests hold its digest to.
    assert_eq!(
        marketplace::tree_digest(&known),
        "a3c23a2dfac2e8258932790639a5f80aafe38a56d4f39e36dafe1cf093416f31"
    );
}

#[test]
fn removing_takes_the_marker_and_settings_and_leaves_the_marketplace() {
    let output = helper_in_folder(
        r#"
request = open(os.path.join(folder, 'request.json'), 'rb').read()
installed = run('install', request)
removed = run('remove')
print(json.dumps([installed[0], removed, [os.path.lexists(path) for path in (module.MARKER,
    os.path.dirname(module.MARKER), module.SETTINGS, os.path.dirname(module.SETTINGS),
    module.HOOK, module.MARKETPLACE, module.MARKETPLACE + '.digest')]]))
"#,
    );
    let (installed, (code, removed), exists): (i64, (i64, String), Vec<bool>) =
        serde_json::from_str(output.trim()).unwrap();
    assert_eq!((installed, code), (0, 0));
    assert!(expect_state(&removed, "removed", "removing").is_ok());
    assert_eq!(exists, [false, false, false, false, false, true, true]);
}

#[test]
fn a_request_with_a_bad_marketplace_writes_nothing() {
    let output = helper_in_folder(
        r#"
request = json.load(open(os.path.join(folder, 'request.json')))
answers = []
for marketplace in ({'../escape': 'x'}, None, {}):
    request['marketplace'] = marketplace
    answers.append(run('install', json.dumps(request).encode()))
del request['marketplace']
answers.append(run('install', json.dumps(request).encode()))
print(json.dumps([answers, os.listdir(root)]))
"#,
    );
    let (answers, listing): (Vec<(i64, String)>, Vec<String>) =
        serde_json::from_str(output.trim()).unwrap();
    assert_eq!(answers, vec![(3, String::new()); 4], "refused");
    assert_eq!(listing, Vec::<String>::new());
}

#[test]
fn a_marketplace_that_cannot_be_written_leaves_the_hook_working() {
    let output = helper_in_folder(
        r#"
request = open(os.path.join(folder, 'request.json'), 'rb').read()
share = os.path.dirname(os.path.dirname(module.MARKETPLACE))
os.makedirs(share)
# Something that is no folder where the marketplace's folder goes.
open(os.path.dirname(module.MARKETPLACE), 'w').close()
answer = run('install', request)
print(json.dumps([answer, read(module.MARKER), os.path.exists(module.SETTINGS)]))
"#,
    );
    let ((code, answer), marker, has_settings): ((i64, String), String, bool) =
        serde_json::from_str(output.trim()).unwrap();
    assert_eq!(code, 0);
    assert_eq!(
        marketplace_state(&answer),
        Some(MarketplaceState::Unavailable)
    );
    assert!(expect_state(&answer, "installed", "installing").is_ok());
    assert_eq!(marker, "{\"v\":1}");
    assert!(has_settings);
}

#[test]
fn the_follower_output_is_parsed() {
    assert_eq!(parse_output("K"), Some(FollowOutput::Keepalive));
    assert_eq!(
        parse_output("P 12 0"),
        Some(FollowOutput::Moved(FollowPosition {
            inode: 12,
            offset: 0
        }))
    );
    let Some(FollowOutput::Line { position, line }) = parse_output(
        r#"L 12 98 {"v":1,"event":"Stop","session":"s1","project":null,"kind":null,"at":5}"#,
    ) else {
        panic!("a line");
    };
    assert_eq!(
        position,
        FollowPosition {
            inode: 12,
            offset: 98
        }
    );
    let Some(MonitorLine::Hook(line)) = line else {
        panic!("a hook line");
    };
    assert_eq!(line.event, HookEvent::Stop);
    assert_eq!(
        parse_output("L 12 99 garbage"),
        Some(FollowOutput::Line {
            position: FollowPosition {
                inode: 12,
                offset: 99
            },
            line: None
        })
    );
    for bad in ["", "X 1 2", "P one 2", "L 1", "L -1 2 {}"] {
        assert_eq!(parse_output(bad), None, "{bad}");
    }
}

#[test]
fn the_command_names_its_operation_and_quotes_the_helper() {
    let command = command("follow", "7 120");
    assert!(command.starts_with("# cm-monitor: follow\npython3 -I -c '"));
    assert!(command.ends_with(" follow 7 120"));
    assert!(!command.contains("sudo"));
}

#[test]
fn the_hook_keeps_only_the_event_session_folder_kind_and_time() {
    let lines = hook_lines(&[
        event(
            "SessionStart",
            serde_json::json!({"source": "startup", "model": "claude-opus-5"}),
        ),
        event("UserPromptSubmit", serde_json::json!({"prompt": SECRET})),
        event(
            "PreToolUse",
            serde_json::json!({
                "tool_name": "Edit",
                "tool_input": {"file_path": TOOL_SECRET, "old_string": SECRET, "new_string": SECRET},
                "tool_use_id": "toolu_01",
            }),
        ),
        event(
            "PostToolUse",
            serde_json::json!({
                "tool_name": "Bash",
                "tool_input": {"command": format!("cat {TOOL_SECRET}")},
                "tool_response": {"stdout": SECRET},
            }),
        ),
        event(
            "PermissionRequest",
            serde_json::json!({"tool_name": "Bash", "tool_input": {"command": SECRET}}),
        ),
        event(
            "PreToolUse",
            serde_json::json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [SECRET]}}),
        ),
        event(
            "PreToolUse",
            serde_json::json!({"tool_name": "mcp__browser__navigate", "tool_input": {"url": SECRET}}),
        ),
        event(
            "PreToolUse",
            serde_json::json!({"tool_name": "SomethingNew", "tool_input": {}}),
        ),
        event(
            "Notification",
            serde_json::json!({"notification_type": "permission_prompt", "message": SECRET, "title": SECRET}),
        ),
        event(
            "Stop",
            serde_json::json!({"last_assistant_message": SECRET, "stop_hook_active": false}),
        ),
        event(
            "StopFailure",
            serde_json::json!({"error": "rate_limit", "last_assistant_message": SECRET}),
        ),
        event("SessionEnd", serde_json::json!({"reason": "other"})),
    ]);
    let kinds: Vec<(String, Option<String>)> = lines
        .iter()
        .map(|text| {
            assert!(!text.contains(SECRET), "{text}");
            assert!(!text.contains("secret"), "{text}");
            assert!(!text.contains("Users"), "{text}");
            assert!(!text.contains("transcript"), "{text}");
            let value: serde_json::Value = serde_json::from_str(text).unwrap();
            let mut keys: Vec<&String> = value.as_object().unwrap().keys().collect();
            keys.sort();
            assert_eq!(
                keys,
                ["at", "desktop", "event", "kind", "project", "session", "v"]
            );
            let line = hook(text);
            assert_eq!(line.account, SessionAccount::Own);
            assert_eq!(line.source, LineSource::Hook);
            assert_eq!(line.project.as_deref(), Some("src"));
            assert_eq!(line.session, "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90");
            (
                value["event"].as_str().unwrap().to_owned(),
                value["kind"].as_str().map(str::to_owned),
            )
        })
        .collect();
    let expected: Vec<(String, Option<String>)> = [
        ("SessionStart", None),
        ("UserPromptSubmit", None),
        ("PreToolUse", Some("editing")),
        ("PostToolUse", Some("running")),
        ("PermissionRequest", Some("permission")),
        ("PreToolUse", Some("question")),
        ("PreToolUse", Some("browsing")),
        ("PreToolUse", Some("other")),
        ("Notification", Some("permission")),
        ("Stop", None),
        ("StopFailure", None),
        ("SessionEnd", None),
    ]
    .into_iter()
    .map(|(event, kind)| (event.to_owned(), kind.map(str::to_owned)))
    .collect();
    assert_eq!(kinds, expected);
}

#[test]
fn the_hook_says_whose_a_session_of_claude_desktop_is() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("home");
    std::fs::create_dir(&home).unwrap();
    python(
        MONITOR_HOOK,
        folder.path(),
        "home = os.path.join(folder, 'home')\n\
         event = lambda name, cwd: json.dumps({'hook_event_name': name, 'session_id': 's', 'cwd': cwd}).encode()\n\
         module.run(event('Stop', '/srv/app'), False, home, 5, 'desktop@example.com')\n\
         # The widest folder name and address together still make one line.\n\
         wide = chr(0x1F600) * 128\n\
         module.run(event('Stop', '/srv/' + wide), False, home, 6, chr(0xE9) * 121 + '@example.com')\n\
         module.run(event('Stop', '/srv/' + wide), False, home, 7)",
    );
    let text =
        std::fs::read_to_string(home.join(".local/state/claude-manager/monitor-events.jsonl"))
            .unwrap();
    let lines: Vec<HookLine> = text.lines().map(hook).collect();
    assert_eq!(
        lines[0].account,
        SessionAccount::Desktop("desktop@example.com".into())
    );
    assert_eq!(lines[0].project.as_deref(), Some("app"));
    assert!(matches!(&lines[1].account, SessionAccount::Desktop(_)));
    assert_eq!(lines[1].project, None, "the address matters more");
    assert_eq!(
        lines[2].project.as_deref().map(|name| name.chars().count()),
        Some(128)
    );
}

#[test]
fn the_hook_skips_what_it_does_not_report() {
    let lines = hook_lines(&[
        event(
            "Notification",
            serde_json::json!({"notification_type": "auth_success", "message": "x"}),
        ),
        event("SubagentStart", serde_json::json!({})),
        event("PreCompact", serde_json::json!({})),
        serde_json::json!({"hook_event_name": "Stop", "session_id": "has space"}),
        serde_json::json!({"hook_event_name": "Stop", "session_id": "x".repeat(65)}),
        serde_json::json!({"hook_event_name": "Stop"}),
        serde_json::json!(["not", "an", "object"]),
    ]);
    assert_eq!(lines, Vec::<String>::new());
}

#[test]
fn the_hook_names_no_folder_for_home_and_trims_odd_names() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        MONITOR_HOOK,
        folder.path(),
        "print(json.dumps([\n\
         \x20   module.project_of('/home/george', '/home/george'),\n\
         \x20   module.project_of('/home/george/', '/home/george'),\n\
         \x20   module.project_of('/', '/home/george'),\n\
         \x20   module.project_of('relative/path', '/home/george'),\n\
         \x20   module.project_of(None, '/home/george'),\n\
         \x20   module.project_of('/srv/a/../b', '/home/george'),\n\
         \x20   module.project_of('/srv/bell\\x07name', '/home/george'),\n\
         \x20   module.project_of('/srv/' + 'n' * 300, '/home/george'),\n\
         ]))",
    );
    let names: Vec<Option<String>> = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(
        names[..7],
        [
            None,
            None,
            None,
            None,
            None,
            Some("b".into()),
            Some("bellname".into())
        ]
    );
    assert_eq!(names[7].as_deref().map(str::len), Some(128));
}

#[test]
fn the_hook_reads_the_fields_of_an_oversized_event() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        MONITOR_HOOK,
        folder.path(),
        "import io\n\
         payload = json.dumps({'session_id': 's-1', 'cwd': '/srv/app', 'hook_event_name': 'PostToolUse',\n\
         \x20   'tool_name': 'Read', 'tool_response': 'x' * (3 << 20)}).encode()\n\
         head, is_cut = module.read_input(io.BytesIO(payload))\n\
         fields = module.fields_of(head, is_cut)\n\
         print(json.dumps([is_cut, len(head), module.line_for(fields, '/home/u', 7)]))",
    );
    let (is_cut, length, line): (bool, usize, String) =
        serde_json::from_str(output.trim()).unwrap();
    assert!(is_cut);
    assert_eq!(length, 1 << 20);
    let line = hook(line.trim());
    assert_eq!(line.event, HookEvent::PostToolUse);
    assert_eq!(line.kind, Some(HookKind::Reading));
    assert_eq!(line.project.as_deref(), Some("app"));
}

#[test]
fn the_hook_exits_quietly_on_anything_it_cannot_use() {
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("monitor-hook");
    std::fs::write(&script, MONITOR_HOOK).unwrap();
    // Inputs it drops before looking up the home folder, so nothing is written anywhere.
    for input in [
        &b""[..],
        b"\xff\xfe not json",
        b"{\"hook_event_name\": \"Nope\"}",
        b"{\"hook_event_name\": \"Stop\", \"session_id\": \"bad id\"}",
    ] {
        let input_file = folder.path().join("input");
        std::fs::write(&input_file, input).unwrap();
        let mut command = Command::new("python3");
        command
            .arg("-IS")
            .arg(&script)
            .stdin(std::fs::File::open(&input_file).unwrap())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let output = cm_platform::spawn_std_child(&mut command)
            .unwrap()
            .wait_with_output()
            .unwrap();
        assert!(output.status.success(), "{input:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{input:?}"
        );
    }
}

#[test]
fn the_follower_reports_lines_with_their_positions_and_empties_a_read_file() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        HELPER,
        folder.path(),
        "import io\n\
         module.EMPTY_AT = 40\n\
         path = os.path.join(folder, 'events.jsonl')\n\
         out = io.BytesIO()\n\
         follower = module.Follower(path, 0, 0, out)\n\
         follower.step()\n\
         with open(path, 'ab') as f: f.write(b'first\\n' + b'x' * 3000 + b'\\nsecond\\npart')\n\
         while follower.step(): pass\n\
         with open(path, 'ab') as f: f.write(b'ial\\n' + b'y' * 30 + b'\\n')\n\
         while follower.step(): pass\n\
         size_after = os.path.getsize(path)\n\
         with open(path, 'ab') as f: f.write(b'third\\n')\n\
         while follower.step(): pass\n\
         print(json.dumps([out.getvalue().decode(), size_after, follower.offset]))",
    );
    let (printed, size_after, offset): (String, u64, u64) =
        serde_json::from_str(output.trim()).unwrap();
    let lines: Vec<&str> = printed.lines().collect();
    let inode = lines[0]
        .strip_prefix("P ")
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    assert_eq!(lines[0], format!("P {inode} 0"));
    assert_eq!(lines[1], format!("L {inode} 6 first"));
    // The overlong line is skipped, but its bytes still count.
    assert_eq!(lines[2], format!("L {inode} 3014 second"));
    assert_eq!(lines[3], format!("L {inode} 3022 partial"));
    assert_eq!(lines[4], format!("L {inode} 3053 {}", "y".repeat(30)));
    assert_eq!(lines[5], format!("P {inode} 0"), "emptied once read");
    assert_eq!(size_after, 0);
    assert_eq!(lines[6], format!("L {inode} 6 third"));
    assert_eq!(offset, 6);
}

#[test]
fn the_follower_starts_over_on_a_truncated_or_replaced_file() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        HELPER,
        folder.path(),
        "import io\n\
         path = os.path.join(folder, 'events.jsonl')\n\
         with open(path, 'wb') as f: f.write(b'one\\ntwo\\n')\n\
         inode = os.stat(path).st_ino\n\
         out = io.BytesIO()\n\
         follower = module.Follower(path, inode, 4, out)\n\
         while follower.step(): pass\n\
         open(path, 'wb').close()\n\
         follower.step()\n\
         with open(path, 'ab') as f: f.write(b'three\\n')\n\
         while follower.step(): pass\n\
         os.rename(path, path + '.old')\n\
         with open(path, 'wb') as f: f.write(b'four\\n')\n\
         for _ in range(3): follower.step()\n\
         print(json.dumps([out.getvalue().decode(), inode, os.stat(path).st_ino]))",
    );
    let (printed, inode, replaced): (String, u64, u64) =
        serde_json::from_str(output.trim()).unwrap();
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(
        lines,
        [
            format!("L {inode} 8 two"),
            format!("P {inode} 0"),
            format!("L {inode} 6 three"),
            format!("P {replaced} 0"),
            format!("L {replaced} 5 four"),
        ]
    );
}

#[test]
fn a_new_follower_takes_over_and_the_one_before_stops_unread() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        HELPER,
        folder.path(),
        "import io, threading, time\n\
         module.EMPTY_AT = 1\n\
         events = os.path.join(folder, 'events')\n\
         path = os.path.join(events, module.EVENTS_NAME)\n\
         first = module.Claim(events)\n\
         assert first.take(1)\n\
         out = io.BytesIO()\n\
         follower = module.Follower(path, 0, 0, out, first)\n\
         def run():\n\
         \x20   follower.run(30)\n\
         \x20   first.release()\n\
         thread = threading.Thread(target=run)\n\
         thread.start()\n\
         second = module.Claim(events)\n\
         started = time.monotonic()\n\
         took = second.take(5)\n\
         waited = time.monotonic() - started\n\
         thread.join(5)\n\
         with open(path, 'ab') as f: f.write(b'unread\\n')\n\
         time.sleep(0.6)\n\
         third = module.Claim(events)\n\
         is_third_in = third.take(0)\n\
         print(json.dumps([took, waited, thread.is_alive(), out.getvalue().decode(),\n\
         \x20   os.path.getsize(path), second.is_held(), is_third_in]))",
    );
    let (took, waited, is_alive, printed, size, is_held, is_third_in): (
        bool,
        f64,
        bool,
        String,
        u64,
        bool,
        bool,
    ) = serde_json::from_str(output.trim()).unwrap();
    assert!(took, "the new follower got the file");
    assert!(
        waited < 2.0,
        "the old one noticed within a poll or so: {waited}"
    );
    assert!(!is_alive, "the old one stopped");
    assert!(!printed.contains("unread"), "{printed}");
    assert_eq!(size, 7, "nothing read it, so nothing emptied it");
    assert!(!is_held, "a third follower named itself");
    assert!(
        !is_third_in,
        "but waits while the second still holds the lock"
    );
}

#[test]
fn clearing_stops_the_follower_and_removes_its_files() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        HELPER,
        folder.path(),
        "import io, threading\n\
         events = os.path.join(folder, 'events')\n\
         claim = module.Claim(events)\n\
         assert claim.take(1)\n\
         path = os.path.join(events, module.EVENTS_NAME)\n\
         with open(path, 'ab') as f: f.write(b'line\\n')\n\
         follower = module.Follower(path, 0, 0, io.BytesIO(), claim)\n\
         def run():\n\
         \x20   follower.run(30)\n\
         \x20   claim.release()\n\
         thread = threading.Thread(target=run)\n\
         thread.start()\n\
         module.clear_folder(events)\n\
         thread.join(5)\n\
         print(json.dumps([thread.is_alive(), os.path.exists(events)]))",
    );
    let (is_alive, exists): (bool, bool) = serde_json::from_str(output.trim()).unwrap();
    assert!(!is_alive);
    assert!(!exists, "the event folder is gone");
}

#[test]
fn the_helper_sees_files_it_did_not_write_as_unsafe() {
    let folder = tempfile::tempdir().unwrap();
    let output = python(
        HELPER,
        folder.path(),
        "path = os.path.join(folder, 'mine')\n\
         open(path, 'w').close()\n\
         link = os.path.join(folder, 'link')\n\
         os.symlink(path, link)\n\
         print(json.dumps([module.state_of(path), module.state_of(link),\n\
         \x20   module.state_of(os.path.join(folder, 'none'))]))",
    );
    let states: Vec<RootFile> = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(
        states,
        [RootFile::Unsafe, RootFile::Unsafe, RootFile::Missing]
    );
}
