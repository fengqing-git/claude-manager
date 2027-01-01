//! An account's servers in the words of agy's own settings (`mcp_config.json`), and those of a
//! folder in the words of ACP, from the list and the permission rules Claude Code gets.

use cm_chat::agy::OWN_SERVERS;
use cm_instance::{AGY_MCP, AgyTools, MCP_BRIDGE, agy_server_name};
use serde_json::{Map, Value, json};

use crate::crew::{LEAD_ALLOW_RULE, LEAD_SERVER_NAME, TASK_ALLOW_RULE, TASK_SERVER_NAME};
use crate::mcp::builtin_sessions;
use crate::mcp::codex::{LEAD, SESSIONS, TASK, is_ours};
use crate::mcp::offer::{Offer, bridged};

/// As long as Claude Code waits for a tool. agy gives up after three minutes, while a build on
/// this computer first waits its turn, and the crew's merge waits for the checks.
const TOOL_TIMEOUT_S: u64 = 100_000;

/// By which `agy-mcp` tells whose a server is (`apps/desktop/guest/agy/processes.py`).
const CHAT: &str = "CM_AGY_CHAT";

/// The servers that a conversation has for itself, each with the rule that lets its tools
/// through: the crew's, and a person's own for its sub-sessions, where a start has a card of its
/// own.
const OWN: [(&str, &str, &str); 3] = [
    (TASK_SERVER_NAME, TASK, TASK_ALLOW_RULE),
    (LEAD_SERVER_NAME, LEAD, LEAD_ALLOW_RULE),
    (
        builtin_sessions::NAME,
        SESSIONS,
        builtin_sessions::ALLOW_RULE,
    ),
];

/// What the account's agy gets. What it cannot use is left out: the older kind of address
/// (`sse`), and a name of which nothing is left.
///
/// Our own servers have their names whatever else there is: the rules, the hook and what agy is
/// told go by them. After them come those whose name agy takes as it is; one that is to have
/// another name gets a number where that is taken.
pub(super) fn tools(offer: Offer) -> AgyTools {
    let mut entries: Vec<(String, Value)> = Vec::new();
    entries.extend(OWN.map(|(name, id, _)| (name.to_owned(), bridged(id))));
    entries.extend(offer.entries);
    entries.sort_by_key(|(name, entry)| {
        let is_taken_as_it_is = agy_server_name(name).as_deref() == Some(name);
        (!is_ours(entry), !is_taken_as_it_is)
    });
    let ours = entries.iter().filter(|(_, entry)| is_ours(entry));
    let ours: Vec<&str> = ours.map(|(name, _)| name.as_str()).collect();
    let allowed = offer
        .allowed
        .into_iter()
        .chain(OWN.map(|(_, _, rule)| rule));
    let approved = allowed.filter(|rule| ours.iter().any(|name| is_about(rule, name)));
    let approved = approved.map(str::to_owned).collect();

    let mut servers = Map::new();
    for (name, entry) in &entries {
        match (agy_server_name(name), server(entry)) {
            (Some(taken), Some(server)) => {
                servers.insert(free(&servers, taken), server);
            }
            _ => {
                tracing::debug!(server = %name, "agy has no way to reach this MCP server, or no name for it");
            }
        }
    }
    AgyTools { servers, approved }
}

/// Whether the rule lets through the server called `name`, or some of its tools.
fn is_about(rule: &str, name: &str) -> bool {
    let rest = rule
        .strip_prefix("mcp__")
        .and_then(|rest| rest.strip_prefix(name));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("__"))
}

fn server(entry: &Value) -> Option<Value> {
    let limit = TOOL_TIMEOUT_S;
    if entry["command"] == MCP_BRIDGE {
        // It says itself where the conversation works, and whose it is.
        let id = entry.pointer("/args/1")?;
        return Some(json!({ "command": AGY_MCP, "args": [id], "timeoutSeconds": limit }));
    }
    if let Some(command) = entry.get("command") {
        let args = &entry["args"];
        return Some(json!({ "command": command, "args": args, "timeoutSeconds": limit }));
    }
    // The other kind is the older one, `sse`.
    if entry["type"] != "http" {
        return None;
    }
    let mut server = json!({ "serverUrl": entry["url"], "timeoutSeconds": limit });
    if let Some(headers) = entry.get("headers") {
        server["headers"] = headers.clone();
    }
    Some(server)
}

/// `mcpServers` of a conversation in the chat host `chat`: these servers, as ACP spells them. Of two
/// that agy would call the same, the first has the name; one called as the plugin's are is left
/// out, as it would pass for ours.
pub(super) fn over_acp<'a>(
    entries: impl Iterator<Item = (&'a String, &'a Value)>,
    chat: &str,
) -> Vec<Value> {
    let mut servers = Map::new();
    for (name, entry) in entries {
        let taken = agy_server_name(name).filter(|taken| !taken.starts_with(OWN_SERVERS));
        match (taken, server_over_acp(entry, chat)) {
            (Some(taken), Some(mut server)) if !servers.contains_key(&taken) => {
                server["name"] = json!(taken);
                servers.insert(taken, server);
            }
            _ => {
                tracing::debug!(server = %name, "agy has no way to reach this MCP server of a folder, or no name for it");
            }
        }
    }
    servers.into_iter().map(|(_, server)| server).collect()
}

fn server_over_acp(entry: &Value, chat: &str) -> Option<Value> {
    if entry["command"] == MCP_BRIDGE {
        let id = entry.pointer("/args/1")?;
        // As the plugin's have it from the program that starts them.
        let env = json!([{ "name": CHAT, "value": chat }]);
        return Some(json!({ "command": AGY_MCP, "args": [id], "env": env }));
    }
    if entry["type"] != "http" {
        return None;
    }
    let headers = entry.get("headers").and_then(Value::as_object);
    let headers = headers.into_iter().flatten();
    let headers: Vec<Value> = headers
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect();
    Some(json!({ "type": "http", "url": entry["url"], "headers": headers }))
}

fn free(servers: &Map<String, Value>, name: String) -> String {
    if !servers.contains_key(&name) {
        return name;
    }
    let numbered = (2..).map(|number| {
        let number = format!("_{number}");
        // It was as long as agy takes them, maybe.
        let kept = name.len().min(LONGEST - number.len());
        format!("{}{number}", &name[..kept])
    });
    let mut numbered = numbered.filter(|name| !servers.contains_key(name));
    numbered.next().unwrap_or(name)
}

/// A name with a number stays within what [`agy_server_name`] leaves of one.
const LONGEST: usize = 32;

#[cfg(test)]
mod tests {
    use cm_instance::AGY_PLUGIN_NAME;

    use super::*;
    use crate::mcp::codex::approved_with_codex;
    use crate::mcp::{builtin, builtin_developer, builtin_feedback, builtin_pages};

    fn spelled(entries: Value, allowed: &[&'static str]) -> AgyTools {
        tools(Offer {
            entries: entries.as_object().unwrap().clone(),
            allowed: allowed.to_vec(),
            servers: 0,
        })
    }

    fn started(id: &str) -> Value {
        json!({
            "command": "/usr/local/libexec/cm/agy-mcp",
            "args": [id],
            "timeoutSeconds": 100_000,
        })
    }

    #[test]
    fn each_kind_of_server_is_said_as_agy_takes_it() {
        let entries = json!({
            "chrome": bridged("user:chrome"),
            "web": { "type": "http", "url": "http://127.0.0.1:41000/mcp" },
            "remote": { "type": "http", "url": "https://mcp.example.com/mcp",
                "headers": { "Authorization": "Bearer made-up" } },
            "older": { "type": "sse", "url": "https://mcp.example.com/sse" },
        });
        let expected = json!({
            "task": started("builtin:own/task"),
            "crew": started("builtin:own/crew"),
            "cm": started("builtin:own/cm"),
            "chrome": started("user:chrome"),
            "web": { "serverUrl": "http://127.0.0.1:41000/mcp", "timeoutSeconds": 100_000 },
            "remote": {
                "serverUrl": "https://mcp.example.com/mcp",
                "headers": { "Authorization": "Bearer made-up" },
                "timeoutSeconds": 100_000,
            },
        });
        assert_eq!(Value::Object(spelled(entries, &[]).servers), expected);
    }

    /// The hook lets through what the rules do, by the names they have.
    #[test]
    fn our_servers_keep_their_names_and_their_rules_and_nobody_else_gets_either() {
        let mut allowed = vec![
            builtin::ALLOW_RULE,
            builtin_feedback::ALLOW_RULE,
            builtin_pages::ALLOW_RULE,
            crate::ssh_servers::ALLOW_RULE,
        ];
        allowed.extend(builtin_developer::ALLOWED_WITHOUT_ASKING);
        let entries = json!({
            (builtin::NAME): bridged(builtin::ID),
            (builtin_feedback::NAME): bridged(builtin_feedback::ID),
            (builtin_pages::NAME): bridged(builtin_pages::ID),
            (builtin_developer::NAME): bridged(builtin_developer::ID),
            // Somebody's own that is called as ours is.
            "ssh": bridged("user:ssh"),
            "task": bridged("manual:task"),
            "cm": bridged("user:cm"),
            "cm pages": bridged("user:cm pages"),
            "cm.pages": bridged("user:cm.pages"),
            "cm_pages": bridged("user:cm_pages"),
        });
        let tools = spelled(entries, &allowed);
        let of = |name: &str| tools.servers[name]["args"][0].as_str().unwrap().to_owned();
        for (name, id) in [
            ("host", builtin::ID),
            ("cm-pages", builtin_pages::ID),
            ("task", "builtin:own/task"),
            ("task_2", "manual:task"),
            ("cm", "builtin:own/cm"),
            ("cm_2", "user:cm"),
            ("ssh", "user:ssh"),
            ("cm_pages", "user:cm_pages"),
            ("cm_pages_2", "user:cm pages"),
            ("cm_pages_3", "user:cm.pages"),
        ] {
            assert_eq!(of(name), id, "{name}");
        }
        let mut expected = vec!["mcp__host", "mcp__cm-feedback", "mcp__cm-pages"];
        expected.extend(builtin_developer::ALLOWED_WITHOUT_ASKING);
        expected.extend(["mcp__task", "mcp__crew", "mcp__cm"]);
        // Not `mcp__ssh`: the server of that name is somebody else's.
        assert_eq!(tools.approved, expected);
    }

    /// What goes without asking is one list for both agents, tool by tool.
    #[test]
    fn what_needs_no_asking_is_what_codex_lets_through() {
        let mut allowed = vec![
            builtin::ALLOW_RULE,
            builtin_feedback::ALLOW_RULE,
            builtin_pages::ALLOW_RULE,
            crate::ssh_servers::ALLOW_RULE,
        ];
        allowed.extend(builtin_developer::ALLOWED_WITHOUT_ASKING);
        let entries = json!({
            (builtin::NAME): bridged(builtin::ID),
            (builtin_feedback::NAME): bridged(builtin_feedback::ID),
            (builtin_pages::NAME): bridged(builtin_pages::ID),
            (builtin_developer::NAME): bridged(builtin_developer::ID),
            "ssh": bridged(crate::ssh_servers::SERVER_ID),
            "notes": bridged("user:notes"),
        });
        // A conversation with Codex is given what is its own as it is opened (`codex/servers.rs`).
        let of_its_own = [
            TASK_ALLOW_RULE,
            LEAD_ALLOW_RULE,
            builtin_sessions::ALLOW_RULE,
        ];
        let mut with_codex = entries.clone();
        for (name, id, _) in OWN {
            with_codex[name] = bridged(id);
        }
        for allowed in [allowed.as_slice(), &[builtin::ALLOW_RULE], &[]] {
            let mut ours = spelled(entries.clone(), allowed).approved;
            ours.sort();
            let allowed = [allowed, &of_its_own].concat();
            let mut codexs = approved_with_codex(with_codex.as_object().unwrap(), &allowed);
            codexs.sort();
            assert_eq!(ours, codexs);
            assert_eq!(ours.len(), allowed.len(), "none got lost");
        }
    }

    /// The engine, the hook and this list go by the same names.
    #[test]
    fn the_plugins_servers_are_called_as_the_engine_knows_them() {
        assert_eq!(format!("{AGY_PLUGIN_NAME}_"), OWN_SERVERS);
    }

    #[test]
    fn a_folders_servers_are_said_as_acp_takes_them() {
        let entries = json!({
            "a.b": { "type": "http", "url": "http://127.0.0.1:41000/mcp" },
            "a_b": bridged("project:/work:a_b"),
            "claude-manager_host": bridged("project:/work:host"),
            "notes": bridged("project:/work:notes"),
            "older": { "type": "sse", "url": "https://mcp.example.com/sse" },
            "remote": { "type": "http", "url": "https://mcp.example.com/mcp",
                "headers": { "Authorization": "Bearer made-up" } },
        });
        let chat = "0f4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b";
        let expected = json!([
            { "name": "a_b", "type": "http", "url": "http://127.0.0.1:41000/mcp", "headers": [] },
            {
                "name": "notes",
                "command": "/usr/local/libexec/cm/agy-mcp",
                "args": ["project:/work:notes"],
                "env": [{ "name": "CM_AGY_CHAT", "value": chat }],
            },
            {
                "name": "remote",
                "type": "http",
                "url": "https://mcp.example.com/mcp",
                "headers": [{ "name": "Authorization", "value": "Bearer made-up" }],
            },
        ]);
        let said = over_acp(entries.as_object().unwrap().iter(), chat);
        assert_eq!(Value::Array(said), expected);
    }

    #[test]
    fn a_name_agy_would_give_no_tools_to_is_made_one_it_takes() {
        let long = "a".repeat(40);
        let entries = json!({
            "\u{7b14}\u{8bb0}": bridged("user:none"),
            "a.b/c": bridged("user:signs"),
            (long.clone()): bridged("user:long"),
            (format!("{long}b")): bridged("user:longer"),
        });
        let tools = spelled(entries, &[]);
        let names: Vec<&str> = tools.servers.keys().map(String::as_str).collect();
        let cut = "a".repeat(32);
        let numbered = format!("{}_2", "a".repeat(30));
        // With the three that every conversation has.
        assert_eq!(names.len(), 6, "{names:?}");
        for name in ["a_b_c", cut.as_str(), numbered.as_str()] {
            assert!(names.contains(&name), "{name}: {names:?}");
        }
    }
}
