use std::process::{Command, Stdio};

use super::*;

fn offer(has_ssh: bool, allowed: &[&'static str]) -> DesktopOffer {
    DesktopOffer {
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

/// Only the hook that records Claude Desktop's account.
fn account_hooks() -> Value {
    json!({
        "SessionStart": [{
            "hooks": [{
                "type": "command",
                "command": "/usr/bin/python3 -IS \"${CLAUDE_PLUGIN_ROOT}/hooks/account.py\"",
                "timeout": 5,
            }],
        }],
    })
}

/// The build guard's hooks with that one.
fn guard_hooks() -> Value {
    let mut hooks = cm_instance::build_guard_settings()["hooks"].clone();
    let account = account_hooks()["SessionStart"][0].clone();
    hooks["SessionStart"].as_array_mut().unwrap().push(account);
    hooks
}

#[test]
fn the_account_claude_desktop_is_signed_in_with_is_always_recorded() {
    let none = compose(Some(&offer(false, &[])), false);
    assert!(!none.has_shell_prefix);
    let unknown = compose(None, false);
    assert_eq!(unknown.preparation.chat_servers, None);
    for features in [&none, &unknown] {
        let plugin = features.preparation.plugin.as_ref().unwrap();
        assert_eq!(file(plugin, HOOKS).unwrap()["hooks"], account_hooks());
        assert_eq!(file(plugin, SERVERS), None);
        assert_eq!(
            plugin.files().get("hooks/account.py").map(String::as_str),
            Some(DESKTOP_ACCOUNT_HOOK)
        );
        assert_eq!(plugin.files().len(), 3);
    }
}

#[test]
fn ssh_comes_from_the_plugin_as_in_a_sessions_mcp_config() {
    let features = compose(Some(&offer(true, &[])), false);
    let plugin = features.preparation.plugin.unwrap();
    let servers = file(&plugin, SERVERS).unwrap();
    assert_eq!(
        servers["mcpServers"],
        json!({"ssh": {"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:ssh"]}})
    );
    let hooks = file(&plugin, HOOKS).unwrap();
    assert_eq!(
        hooks["hooks"],
        account_hooks(),
        "no guard, nothing to allow"
    );
    let manifest = file(&plugin, MANIFEST).unwrap();
    assert_eq!(manifest["name"], PLUGIN_NAME);
    assert_eq!(manifest["engines"]["claude-code"], ">=2.1.323");
}

#[test]
fn the_build_guard_brings_the_sessions_three_hooks_and_the_shell() {
    let features = compose(Some(&offer(false, &[])), true);
    assert!(features.has_shell_prefix);
    let plugin = features.preparation.plugin.unwrap();
    let hooks = file(&plugin, HOOKS).unwrap();
    assert_eq!(hooks["hooks"], guard_hooks(), "the same hooks and commands");
    assert_eq!(file(&plugin, SERVERS), None);
    let without = compose(Some(&offer(true, &[])), false);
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
    assert_eq!(file(&plugin, HOOKS).unwrap()["hooks"], guard_hooks());
    assert_eq!(unknown.preparation.chat_servers, None);
}

#[test]
fn pre_approves_exactly_what_the_cli_allows_under_the_code_tabs_names() {
    let allowed = ["mcp__host", "mcp__cm-pages", "mcp__ssh"];
    let features = compose(Some(&offer(true, &allowed)), true);
    let plugin = features.preparation.plugin.unwrap();
    let group = allow_group(&plugin).unwrap();
    let matcher = group["matcher"].as_str().unwrap();
    assert_eq!(
        matcher,
        "^(?:mcp__host|mcp__cm-pages|mcp__plugin_cm-desktop_ssh)__.+$"
    );
    for tool in [
        "mcp__host__run",
        "mcp__cm-pages__publish_page",
        "mcp__plugin_cm-desktop_ssh__run",
    ] {
        assert!(matches(matcher, tool), "{tool}");
    }
    for tool in [
        "mcp__plugin_cm-desktop_team__delegate",
        "mcp__crew__start",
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

    // A server the plugin does not give keeps its registered name.
    let plain = compose(Some(&offer(false, &["mcp__cm-feedback"])), false);
    let plugin = plain.preparation.plugin.unwrap();
    assert_eq!(
        allow_group(&plugin).unwrap()["matcher"],
        "^(?:mcp__cm-feedback)__.+$"
    );
    assert_eq!(file(&plugin, SERVERS), None);
}

#[test]
fn the_chat_tab_gets_the_registered_servers_under_our_prefix() {
    let features = compose(Some(&offer(false, &[])), false);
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
            ..offer(false, &[])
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
    let first = compose(Some(&offer(true, &["mcp__ssh"])), false);
    let again = compose(Some(&offer(true, &["mcp__ssh"])), false);
    let other = compose(Some(&offer(false, &["mcp__ssh"])), false);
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
