//! The MCP configuration a session's Claude Code gets (`--mcp-config`): servers on this
//! computer through the bridge, forwarded ones at their port inside Linux, the others as
//! they are.

use std::collections::BTreeMap;

use cm_instance::MCP_BRIDGE;
use cm_proto::McpRoute;
use serde_json::{Map, Value, json};
use url::{Host, Url};
use zeroize::Zeroizing;

use super::catalog::{Plan, Server};
use super::spec::Secrets;

/// `{"mcpServers": entries}`, with [`entries`] for the servers of one session. `None` when
/// there are none. The text holds header values: it only ever goes into the account's Linux.
pub(crate) fn render_entries(entries: Map<String, Value>) -> Option<Zeroizing<String>> {
    if entries.is_empty() {
        return None;
    }
    let config = json!({"mcpServers": entries});
    Some(Zeroizing::new(config.to_string()))
}

/// One entry per name for `servers`; forwarded servers need their port in `ports` and are
/// left out without one.
pub(crate) fn entries(servers: &[&Server], ports: &BTreeMap<String, u16>) -> Map<String, Value> {
    let mut entries = Map::new();
    for server in servers {
        let entry = match (&server.plan, server.route) {
            (Some(Plan::Run { .. }), _) => json!({
                "type": "stdio",
                "command": MCP_BRIDGE,
                "args": ["connect", server.id],
            }),
            (Some(Plan::Remote { kind, url, headers }), McpRoute::Forwarded) => {
                let Some(port) = ports.get(&server.id) else {
                    continue;
                };
                remote(kind.name(), &inside_linux(url, *port), headers)
            }
            (Some(Plan::Remote { kind, url, headers }), _) => {
                remote(kind.name(), url.as_str(), headers)
            }
            (None, _) => continue,
        };
        entries.insert(server.name.clone(), entry);
    }
    entries
}

fn remote(kind: &str, url: &str, headers: &Secrets) -> Value {
    let mut entry = json!({"type": kind, "url": url});
    if !headers.is_empty() {
        let headers: Map<String, Value> = headers
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.expose().to_owned())))
            .collect();
        entry["headers"] = Value::Object(headers);
    }
    entry
}

/// The URL as Linux reaches it through the hub: same scheme, path and query, at `port` on
/// Linux's own loopback. `localhost` stays `localhost`, so servers that check the host name
/// still accept it.
fn inside_linux(url: &Url, port: u16) -> String {
    let mut inside = url.clone();
    let host = match url.host() {
        Some(Host::Domain(name)) if name.eq_ignore_ascii_case("localhost") => "localhost",
        _ => "127.0.0.1",
    };
    // Both only fail for URLs without a host, which never get here.
    let _ = inside.set_host(Some(host));
    let _ = inside.set_port(Some(port));
    inside.into()
}

#[cfg(test)]
mod tests {
    use cm_proto::McpTransport;

    use super::*;
    use crate::mcp::discovery::Scope;
    use crate::mcp::spec::{RemoteKind, Secret};

    fn server(id: &str, route: McpRoute, plan: Plan) -> Server {
        Server {
            id: id.into(),
            name: id.rsplit(':').next().unwrap().into(),
            scope: Scope::User,
            view: McpTransport::Stdio {
                command: String::new(),
                args: Vec::new(),
                env_names: Vec::new(),
            },
            route,
            problem: None,
            plan: Some(plan),
        }
    }

    fn remote_plan(url: &str, headers: &[(&str, &str)]) -> Plan {
        Plan::Remote {
            kind: RemoteKind::Http,
            url: Url::parse(url).unwrap(),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), Secret::new((*value).to_owned())))
                .collect(),
        }
    }

    #[test]
    fn each_route_becomes_what_linux_can_reach() {
        let chrome = server(
            "user:chrome",
            McpRoute::ThisComputer,
            Plan::Run {
                command: "npx".into(),
                args: vec!["chrome-devtools-mcp".into()],
                env: Secrets::from([("SECRET".to_owned(), Secret::new("never".into()))]),
            },
        );
        let unity = server(
            "local:/Users/me/game:unity",
            McpRoute::Forwarded,
            remote_plan("http://localhost:8090/mcp?x=1", &[("X-Key", "k")]),
        );
        let lan = server(
            "user:nas",
            McpRoute::Forwarded,
            remote_plan("http://192.168.1.5:80/sse", &[]),
        );
        let gone = server(
            "user:gone",
            McpRoute::Forwarded,
            remote_plan("http://localhost:1/", &[]),
        );
        let github = server(
            "user:github",
            McpRoute::Direct,
            remote_plan(
                "https://api.githubcopilot.com/mcp/",
                &[("Authorization", "Bearer t")],
            ),
        );
        let ports = BTreeMap::from([
            ("local:/Users/me/game:unity".to_owned(), 8090),
            ("user:nas".to_owned(), 40123),
        ]);
        let text =
            render_entries(entries(&[&chrome, &unity, &lan, &gone, &github], &ports)).unwrap();
        let config: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            config,
            json!({"mcpServers": {
                "chrome": {"type": "stdio", "command": "/usr/local/libexec/cm/cm-mcp",
                    "args": ["connect", "user:chrome"]},
                "unity": {"type": "http", "url": "http://localhost:8090/mcp?x=1",
                    "headers": {"X-Key": "k"}},
                "nas": {"type": "http", "url": "http://127.0.0.1:40123/sse"},
                "github": {"type": "http", "url": "https://api.githubcopilot.com/mcp/",
                    "headers": {"Authorization": "Bearer t"}},
            }})
        );
        assert!(
            !text.contains("never"),
            "values for this computer stay here"
        );
    }

    #[test]
    fn nothing_to_register_gives_no_config() {
        assert!(render_entries(entries(&[], &BTreeMap::new())).is_none());
    }
}
