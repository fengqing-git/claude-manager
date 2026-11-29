//! What the plugin says of the session's MCP servers (`mcpProtocol.ts`). A server whose name or
//! status is not as agreed is dropped; each name comes once.

use serde::Serialize;
use serde_json::Value;

use super::event::BridgeEvent;
use super::values::{Object, array, one_of, plain, request_id, text_or_empty, whole};

const MAX_SERVERS: usize = 64;
const MAX_NAME_UNITS: usize = 200;
const MAX_ERROR_UNITS: usize = 1000;
const MAX_REPLY_UNITS: usize = 300;
const MAX_TOOLS: u64 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpServerState {
    pub name: String,
    pub status: McpStatus,
    pub source: Option<McpSource>,
    /// How many tools a connected server gives the session.
    pub tools: Option<u64>,
    /// The CLI's own sentence for a server that is not connected.
    pub error: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpStatus {
    Failed,
    NeedsAuth,
    Blocked,
    Unapproved,
    Pending,
    Connected,
    Disabled,
}

/// Where a server is set: Claude Manager's own, one this computer shares, Claude Code's
/// scopes, `--mcp-config`, a plugin, or a claude.ai connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpSource {
    Cm,
    Host,
    User,
    Local,
    Project,
    Session,
    Plugin,
    Claudeai,
}

const STATUSES: &[(&str, McpStatus)] = &[
    ("failed", McpStatus::Failed),
    ("needs_auth", McpStatus::NeedsAuth),
    ("blocked", McpStatus::Blocked),
    ("unapproved", McpStatus::Unapproved),
    ("pending", McpStatus::Pending),
    ("connected", McpStatus::Connected),
    ("disabled", McpStatus::Disabled),
];

const SOURCES: &[(&str, McpSource)] = &[
    ("cm", McpSource::Cm),
    ("host", McpSource::Host),
    ("user", McpSource::User),
    ("local", McpSource::Local),
    ("project", McpSource::Project),
    ("session", McpSource::Session),
    ("plugin", McpSource::Plugin),
    ("claudeai", McpSource::Claudeai),
];

fn parse_server(raw: &Value) -> Option<McpServerState> {
    let raw = raw.as_object()?;
    let name = plain(raw.get("name"), MAX_NAME_UNITS)?;
    let status = one_of(raw.get("status"), STATUSES)?;
    let tools = whole(raw.get("tools"), MAX_TOOLS).filter(|_| status == McpStatus::Connected);
    Some(McpServerState {
        name,
        status,
        source: one_of(raw.get("source"), SOURCES),
        tools,
        error: text_or_empty(raw.get("error"), MAX_ERROR_UNITS),
    })
}

/// An `mcp` or `mcp_reconnect` event; `None` for anything else.
pub(crate) fn parse_mcp_event(raw: &Object) -> Option<BridgeEvent> {
    match raw.get("kind")?.as_str()? {
        "mcp" => {
            let mut servers: Vec<McpServerState> = Vec::new();
            for server in array(raw.get("servers"))?.iter().take(MAX_SERVERS) {
                if let Some(server) = parse_server(server)
                    && !servers.iter().any(|seen| seen.name == server.name)
                {
                    servers.push(server);
                }
            }
            Some(BridgeEvent::Mcp { servers })
        }
        "mcp_reconnect" => Some(BridgeEvent::McpReconnect {
            request_id: request_id(raw.get("requestId"))?,
            server: super::values::text(raw.get("server"), MAX_NAME_UNITS)?,
            text: text_or_empty(raw.get("text"), MAX_REPLY_UNITS),
        }),
        _ => None,
    }
}
