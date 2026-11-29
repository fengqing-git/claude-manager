//! What Claude Desktop in an account's Linux gets of Claude Manager's built-in features, as
//! the owner decided on 2026-11-25 (docs/claude-desktop.md〈內建功能〉): a plugin of its own
//! for the Code tab, with the `team` and `ssh` servers a session the daemon starts would get,
//! the build guard's hooks, a hook that pre-approves the tools such a session may use
//! without asking, and with `team` a hook that tells each session how collaboration works
//! there; and the registered stdio servers for the Chat tab. Claude Code's own
//! settings in Linux are never written, so terminal sessions stay as they are.

use cm_instance::{DESKTOP_CHAT_PREFIX, DesktopPlugin, DesktopPreparation, MCP_BRIDGE};
use serde_json::{Map, Value, json};

use crate::mcp::DesktopOffer;

/// The plugin's name: plugin-provided servers' tools are `mcp__plugin_cm-desktop_<server>__…`.
pub(crate) const PLUGIN_NAME: &str = "cm-desktop";
/// `engines` needs 2.1.323; older versions from 2.1.280, the first that reads
/// `CLAUDE_CODE_PLUGIN_DIRS`, ignore it and load the plugin all the same, which only uses
/// what they have.
const CLAUDE_CODE_VERSIONS: &str = ">=2.1.323";
const MANIFEST: &str = ".claude-plugin/plugin.json";
const HOOKS: &str = "hooks/hooks.json";
const SERVERS: &str = ".mcp.json";
const ALLOW_TIMEOUT_S: u32 = 5;
const GUIDE_TIMEOUT_S: u32 = 5;

/// What a Code tab session with `team` is told as it starts, as the CLI's sessions learn it
/// from the tools themselves: their names there, and that its news never arrives typed in.
/// It has no `'`, so the command needs no more quoting.
const COLLABORATION_GUIDE: &str = "Claude Manager collaboration in Claude Desktop: the team \
    tools of this account are named mcp__plugin_cm-desktop_team__<tool> here (create_tasks, \
    delegate, list_tasks, get_task, wait, accept, send_back, answer, message_task and the \
    rest). Claude Manager cannot type into a Claude Desktop conversation, so no \
    [Collaboration update] message ever arrives here: news of the tasks this conversation \
    hands out (finished, failed, paused, questions, helpers writing to you, the user writing \
    to a helper) comes with the answer to its next team call, in taskUpdates, helperMessages \
    and userMessages, or from wait. When \
    tasks you need are running and nothing else is left to do, call wait rather than ending \
    the turn. The user follows every task, with this conversation as its parent, on the \
    Collaboration page of Claude Manager.";

/// Linux's part, and whether the Code tab runs commands through the build guard's shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopFeatures {
    pub(crate) preparation: DesktopPreparation,
    pub(crate) has_shell_prefix: bool,
}

/// From what the account has now (`offer`; `None` when it could not be read, and then the
/// Chat tab's entries stay as they are) and whether this boot of Linux has the build guard.
pub(crate) fn compose(offer: Option<&DesktopOffer>, has_build_guard: bool) -> DesktopFeatures {
    DesktopFeatures {
        preparation: DesktopPreparation {
            plugin: plugin(offer, has_build_guard),
            chat_servers: offer.map(chat_servers),
        },
        has_shell_prefix: has_build_guard,
    }
}

fn plugin(offer: Option<&DesktopOffer>, has_build_guard: bool) -> Option<DesktopPlugin> {
    let servers = offer.map(plugin_servers).unwrap_or_default();
    let hooks = hooks(offer, &servers, has_build_guard);
    if servers.is_empty() && hooks.is_empty() {
        return None;
    }
    let mut plugin = DesktopPlugin::default().with_file(MANIFEST, pretty(&manifest()));
    if !hooks.is_empty() {
        plugin = plugin.with_file(HOOKS, pretty(&json!({ "hooks": hooks })));
    }
    if !servers.is_empty() {
        plugin = plugin.with_file(SERVERS, pretty(&json!({ "mcpServers": servers })));
    }
    Some(plugin)
}

fn manifest() -> Value {
    json!({
        "name": PLUGIN_NAME,
        "displayName": "Claude Manager",
        "description": "Claude Manager's tools and build guard for this account's Linux",
        "author": { "name": "Claude Manager" },
        "engines": { "claude-code": CLAUDE_CODE_VERSIONS },
    })
}

/// The servers a session the daemon starts gets only for itself, as its `--mcp-config` has
/// them.
fn plugin_servers(offer: &DesktopOffer) -> Map<String, Value> {
    let mut servers = Map::new();
    let bridged =
        |id: &str| json!({ "type": "stdio", "command": MCP_BRIDGE, "args": ["connect", id] });
    if offer.has_team {
        // The id says the conversation calling is in Claude Desktop; the name keeps the tools
        // `mcp__plugin_cm-desktop_team__…`.
        servers.insert(
            crate::team::SERVER_NAME.to_owned(),
            bridged(crate::team::DESKTOP_SERVER_ID),
        );
    }
    if offer.has_ssh {
        servers.insert(
            crate::ssh_servers::SERVER_NAME.to_owned(),
            bridged(crate::ssh_servers::SERVER_ID),
        );
    }
    servers
}

/// The build guard's hooks, the same as a session's `--settings` gets, the guide to
/// collaboration with `team`, and the hook that pre-approves what `--allowedTools` would.
fn hooks(
    offer: Option<&DesktopOffer>,
    servers: &Map<String, Value>,
    has_build_guard: bool,
) -> Map<String, Value> {
    let mut hooks = Map::new();
    if has_build_guard
        && let Some(Value::Object(guard)) = cm_instance::build_guard_settings().remove("hooks")
    {
        hooks = guard;
    }
    if servers.contains_key(crate::team::SERVER_NAME) {
        let guide = json!({
            "hooks": [{
                "type": "command",
                "command": guide_command(),
                "timeout": GUIDE_TIMEOUT_S,
            }],
        });
        match hooks.get_mut("SessionStart") {
            Some(Value::Array(groups)) => groups.push(guide),
            _ => {
                hooks.insert("SessionStart".to_owned(), Value::Array(vec![guide]));
            }
        }
    }
    let prefixes: Vec<String> = offer
        .map(|offer| {
            offer
                .allowed
                .iter()
                .filter_map(|rule| tool_prefix(rule, servers))
                .collect()
        })
        .unwrap_or_default();
    if prefixes.is_empty() {
        return hooks;
    }
    let allow = json!({
        "matcher": allow_matcher(&prefixes),
        "hooks": [{
            "type": "command",
            "command": allow_command(),
            "timeout": ALLOW_TIMEOUT_S,
        }],
    });
    match hooks.get_mut("PreToolUse") {
        Some(Value::Array(groups)) => groups.push(allow),
        _ => {
            hooks.insert("PreToolUse".to_owned(), Value::Array(vec![allow]));
        }
    }
    hooks
}

/// What a session's permission rule `mcp__<server>` covers, as Claude Desktop's Code tab names
/// the tools: the plugin's own servers carry its name; the registered ones keep theirs.
fn tool_prefix(rule: &str, plugin_servers: &Map<String, Value>) -> Option<String> {
    let server = rule.strip_prefix("mcp__")?;
    if plugin_servers.contains_key(server) {
        Some(format!("mcp__plugin_{PLUGIN_NAME}_{server}"))
    } else {
        Some(rule.to_owned())
    }
}

/// Whole tool names only: hook matchers are unanchored regular expressions.
fn allow_matcher(prefixes: &[String]) -> String {
    let alternatives: Vec<String> = prefixes.iter().map(|prefix| escape(prefix)).collect();
    format!("^(?:{})__.+$", alternatives.join("|"))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if "\\^$.|?*+()[]{}/".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Prints the decision; the JSON has no `'`, so it needs no more quoting.
fn allow_command() -> String {
    let decision = json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "permissionDecisionReason": "Claude Manager pre-approves its own tools, as in its terminal sessions",
        },
    });
    format!("printf '%s\\n' '{decision}'")
}

/// Prints the guide as context for the session; the JSON has no `'`.
fn guide_command() -> String {
    let context = json!({
        "hookSpecificOutput": {
            "hookEventName": "SessionStart",
            "additionalContext": COLLABORATION_GUIDE,
        },
    });
    format!("printf '%s\\n' '{context}'")
}

/// The registered stdio servers under our prefix, through the bridge as in `~/.claude.json`.
fn chat_servers(offer: &DesktopOffer) -> Map<String, Value> {
    offer
        .registered
        .iter()
        .map(|(name, id)| {
            (
                format!("{DESKTOP_CHAT_PREFIX}{name}"),
                json!({ "command": MCP_BRIDGE, "args": ["connect", id] }),
            )
        })
        .collect()
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("JSON values serialize");
    text.push('\n');
    text
}

#[cfg(test)]
#[path = "desktop_features_tests.rs"]
mod tests;
