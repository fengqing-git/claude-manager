use std::process::{Command, Stdio};

use super::*;

fn offer(has_team: bool, has_ssh: bool, allowed: &[&'static str]) -> DesktopOffer {
    DesktopOffer {
        has_team,
        has_ssh,
        allowed: allowed.to_vec(),
        registered: vec![
            ("host".to_owned(), "builtin:hostctl".to_owned()),
            ("cm-pages".to_owned(), "builtin:pages".to_owned()),
        ],
    }
}

fn file(plugin: &DesktopPlugin, path: &str) -> Option<Value> {
    plugin
        .files()
        .get(path)
        .map(|text| serde_json::from_str(text).unwrap())
}

/// The hook groups of `event` that run `command`.
fn groups_running<'a>(hooks: &'a Value, event: &str, command: &str) -> Vec<&'a Value> {
    hooks["hooks"][event]
        .as_array()
        .map(|groups| {
            groups
                .iter()
                .filter(|group| {
                    group["hooks"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|hook| hook["command"].as_str().unwrap().contains(command))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn allow_group(plugin: &DesktopPlugin) -> Option<Value> {
    let hooks = file(plugin, HOOKS)?;
    groups_running(&hooks, "PreToolUse", "permissionDecision")
        .first()
        .map(|group| (*group).clone())
}

/// Whether `matcher` picks `tool` as Claude Code tests it: `RegExp.prototype.test`, which
/// Python's `re.search` agrees with for these patterns.
fn matches(matcher: &str, tool: &str) -> bool {
    let mut command = Command::new("python3");
    command
        .arg("-I")
        .arg("-c")
        .arg("import re, sys; sys.exit(0 if re.search(sys.argv[1], sys.argv[2]) else 1)")
        .arg(matcher)
        .arg(tool)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let output = cm_platform::std_child_output(&mut command).unwrap();
    output.status.success()
}

#[test]
fn nothing_to_add_means_no_plugin() {
    let features = compose(Some(&offer(false, false, &[])), false);
    assert_eq!(features.preparation.plugin, None);
    assert!(!features.has_shell_prefix);
    let unknown = compose(None, false);
    assert_eq!(unknown.preparation, DesktopPreparation::default());
}

#[test]
fn team_and_ssh_come_from_the_plugin_as_in_a_sessions_mcp_config() {
    for (has_team, has_ssh) in [(true, false), (false, true), (true, true)] {
        let features = compose(Some(&offer(has_team, has_ssh, &[])), false);
        let plugin = features.preparation.plugin.unwrap();
        let servers = file(&plugin, SERVERS).unwrap();
        let bridged =
            |id: &str| json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", id]});
        assert_eq!(
            servers["mcpServers"]["team"],
            if has_team {
                bridged("builtin:team/desktop")
            } else {
                Value::Null
            }
        );
        assert_eq!(
            servers["mcpServers"]["ssh"],
            if has_ssh {
                bridged("builtin:ssh")
            } else {
                Value::Null
            }
        );
        let hooks = file(&plugin, HOOKS);
        if has_team {
            let hooks = hooks.unwrap();
            assert_eq!(
                hooks["hooks"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .collect::<Vec<_>>(),
                ["SessionStart"],
                "no guard, nothing to allow: only the guide"
            );
        } else {
            assert_eq!(hooks, None, "no guard, nothing to allow");
        }
        let manifest = file(&plugin, MANIFEST).unwrap();
        assert_eq!(manifest["name"], PLUGIN_NAME);
        assert_eq!(manifest["engines"]["claude-code"], ">=2.1.323");
    }
}

#[test]
fn the_build_guard_brings_the_sessions_three_hooks_and_the_shell() {
    let features = compose(Some(&offer(false, false, &[])), true);
    assert!(features.has_shell_prefix);
    let plugin = features.preparation.plugin.unwrap();
    let hooks = file(&plugin, HOOKS).unwrap();
    let guard = cm_instance::build_guard_settings();
    assert_eq!(
        hooks["hooks"], guard["hooks"],
        "the same hooks and commands"
    );
    assert_eq!(file(&plugin, SERVERS), None);
    let without = compose(Some(&offer(true, false, &[])), false);
    let hooks = file(without.preparation.plugin.as_ref().unwrap(), HOOKS).unwrap();
    assert!(
        hooks["hooks"].get("PreToolUse").is_none()
            && hooks["hooks"].get("UserPromptSubmit").is_none(),
        "no guard hooks before this boot put the guard in place: {hooks}"
    );
    assert!(!without.has_shell_prefix);
    // Even when the account's MCP settings could not be read.
    let unknown = compose(None, true);
    assert!(unknown.has_shell_prefix);
    let plugin = unknown.preparation.plugin.unwrap();
    assert_eq!(file(&plugin, HOOKS).unwrap()["hooks"], guard["hooks"]);
    assert_eq!(unknown.preparation.chat_servers, None);
}

#[test]
fn pre_approves_exactly_what_the_cli_allows_under_the_code_tabs_names() {
    let allowed = ["mcp__host", "mcp__cm-pages", "mcp__team", "mcp__ssh"];
    let features = compose(Some(&offer(true, true, &allowed)), true);
    let plugin = features.preparation.plugin.unwrap();
    let group = allow_group(&plugin).unwrap();
    let matcher = group["matcher"].as_str().unwrap();
    assert_eq!(
        matcher,
        "^(?:mcp__host|mcp__cm-pages|mcp__plugin_cm-desktop_team|mcp__plugin_cm-desktop_ssh)__.+$"
    );
    for tool in [
        "mcp__host__run",
        "mcp__cm-pages__publish_page",
        "mcp__plugin_cm-desktop_team__delegate",
        "mcp__plugin_cm-desktop_ssh__run",
    ] {
        assert!(matches(matcher, tool), "{tool}");
    }
    for tool in [
        "mcp__team__delegate",
        "mcp__ssh__run",
        "mcp__hostile__run",
        "mcp__cm-feedback__submit_feedback",
        "mcp__plugin_other_mcp__host__run",
        "Bash",
        "mcp__host",
    ] {
        assert!(!matches(matcher, tool), "{tool}");
    }
    // It answers `allow` and nothing else, quoted for the shell.
    let hook = &group["hooks"][0];
    assert_eq!(hook["type"], "command");
    let command = hook["command"].as_str().unwrap();
    let output = cm_platform::std_child_output(
        Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null()),
    )
    .unwrap();
    let decision: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        decision["hookSpecificOutput"]["permissionDecision"],
        "allow"
    );
    assert_eq!(
        decision["hookSpecificOutput"]["hookEventName"],
        "PreToolUse"
    );
    // The guard's own PreToolUse stays first, beside it.
    let hooks = file(&plugin, HOOKS).unwrap();
    assert_eq!(hooks["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);
    assert_eq!(hooks["hooks"]["PreToolUse"][0]["matcher"], "Bash");

    // A `team` the plugin does not give keeps its registered name.
    let plain = compose(Some(&offer(false, false, &["mcp__cm-feedback"])), false);
    let plugin = plain.preparation.plugin.unwrap();
    assert_eq!(
        allow_group(&plugin).unwrap()["matcher"],
        "^(?:mcp__cm-feedback)__.+$"
    );
    assert_eq!(file(&plugin, SERVERS), None);
}

/// What a hook command prints, run as Claude Code runs it.
fn printed(command: &str) -> Value {
    let output = cm_platform::std_child_output(
        Command::new("/bin/sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null()),
    )
    .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_session_with_team_learns_how_collaboration_works_in_claude_desktop() {
    for has_build_guard in [false, true] {
        let features = compose(Some(&offer(true, false, &["mcp__team"])), has_build_guard);
        let plugin = features.preparation.plugin.unwrap();
        let hooks = file(&plugin, HOOKS).unwrap();
        let guides = groups_running(&hooks, "SessionStart", "additionalContext");
        assert_eq!(guides.len(), 1, "{hooks}");
        assert!(
            guides[0].get("matcher").is_none(),
            "every start, resume, /clear and compact"
        );
        let said = printed(guides[0]["hooks"][0]["command"].as_str().unwrap());
        assert_eq!(said["hookSpecificOutput"]["hookEventName"], "SessionStart");
        let context = said["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert_eq!(context, COLLABORATION_GUIDE);
        assert!(
            !COLLABORATION_GUIDE.contains('\''),
            "quoted as is for the shell"
        );
        for words in [
            "mcp__plugin_cm-desktop_team__",
            "cannot type",
            "taskUpdates",
            "helperMessages",
            "wait",
        ] {
            assert!(context.contains(words), "{words}");
        }
        let starts = hooks["hooks"]["SessionStart"].as_array().unwrap();
        // The guard's own SessionStart stays, before it.
        assert_eq!(starts.len(), if has_build_guard { 2 } else { 1 });
    }
    // Without team, no guide.
    let features = compose(Some(&offer(false, true, &["mcp__ssh"])), true);
    let hooks = file(features.preparation.plugin.as_ref().unwrap(), HOOKS).unwrap();
    assert!(groups_running(&hooks, "SessionStart", "additionalContext").is_empty());
}

#[test]
fn the_chat_tab_gets_the_registered_servers_under_our_prefix() {
    let features = compose(Some(&offer(false, false, &[])), false);
    let servers = features.preparation.chat_servers.unwrap();
    assert_eq!(
        Value::Object(servers),
        json!({
            "cm-host": {"command": MCP_BRIDGE, "args": ["connect", "builtin:hostctl"]},
            "cm-cm-pages": {"command": MCP_BRIDGE, "args": ["connect", "builtin:pages"]},
        })
    );
    let none = compose(
        Some(&DesktopOffer {
            registered: Vec::new(),
            ..offer(false, false, &[])
        }),
        false,
    );
    assert_eq!(
        none.preparation.chat_servers,
        Some(Map::new()),
        "an empty list removes ours"
    );
}

#[test]
fn the_plugin_changes_its_folder_with_its_content() {
    let first = compose(Some(&offer(true, false, &["mcp__team"])), false);
    let again = compose(Some(&offer(true, false, &["mcp__team"])), false);
    let other = compose(Some(&offer(false, false, &["mcp__team"])), false);
    let name = |features: &DesktopFeatures| {
        features
            .preparation
            .plugin
            .as_ref()
            .map(DesktopPlugin::folder_name)
    };
    assert_eq!(name(&first), name(&again));
    assert_ne!(name(&first), name(&other));
}
