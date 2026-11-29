//! MCP servers of this computer offered to every account's Claude Code: the ones configured in
//! Claude Code on this computer, found on their own, and the ones added in Claude Manager.
//! Each can be turned off for some accounts. Secrets (environment values, header values)
//! never leave the daemon: views carry only their names.

use std::collections::BTreeMap;

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// Where a server is configured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum McpSource {
    /// Claude Code's own list for every folder on this computer (`~/.claude.json`).
    ClaudeUser,
    /// Claude Code's list for one project folder (`~/.claude.json` or the project's
    /// `.mcp.json`); offered only to sessions working inside that folder.
    ClaudeProject { path: String },
    /// Added in Claude Manager.
    Manual,
    /// Claude Manager's own `host` server, which gives an account's Linux control of this
    /// computer (commands, screen, input). Off for every account until turned on.
    BuiltIn,
    /// Configured inside one account; never offered to another account or run on the host.
    Vm {
        instance: InstanceId,
        scope: McpVmScope,
        path: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum McpVmScope {
    User,
    Local,
    Project,
}

/// How Claude Code talks to a server, as configured; values of secrets are left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum McpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        /// Names of the environment variables it is given.
        #[serde(default)]
        env_names: Vec<String>,
    },
    Http {
        url: String,
        #[serde(default)]
        header_names: Vec<String>,
    },
    Sse {
        url: String,
        #[serde(default)]
        header_names: Vec<String>,
    },
}

/// How an account's Claude Code reaches a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum McpRoute {
    /// Runs on this computer; Claude Manager starts it for each connection from an account.
    ThisComputer,
    /// Listens on this computer or its local network; Claude Manager forwards connections.
    Forwarded,
    /// On the internet: the account connects to it itself, through its own proxy.
    Direct,
    /// Runs or connects inside the account where it was configured.
    InVm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    /// Stable while the server keeps its source and name.
    pub id: String,
    /// The name Claude Code knows it by, in the account as on this computer.
    pub name: String,
    pub source: McpSource,
    pub transport: McpTransport,
    pub route: McpRoute,
    /// Accounts it is turned off for; every other account has it.
    #[serde(default)]
    pub disabled_for: Vec<InstanceId>,
    /// Why it cannot be offered as configured, in English for logs; `null` when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<String>,
    /// A server from an account's Linux that the last scan there did not get to: what is
    /// shown is the last known setup, kept until a later scan sees it again or finishes
    /// without it. Its `problem` then says so in English rather than naming a fault.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_stale: bool,
}

/// Result of `mcp.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct McpServers {
    pub servers: Vec<McpServer>,
}

/// Result of `host.status`: what controlling this computer needs and who does it now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostControlStatus {
    /// Whether the control program is installed with this Claude Manager.
    pub available: bool,
    /// macOS "Screen Recording" for Claude Manager; `None` where there is no such setting.
    pub screen_recording: Option<bool>,
    /// macOS "Accessibility" for Claude Manager; `None` where there is no such setting.
    pub accessibility: Option<bool>,
    /// Accounts whose Claude Code is connected to the `host` server right now.
    pub active: Vec<InstanceId>,
    /// Why the permissions are unknown, once checking them has failed more than once in a
    /// row; `None` while checks work or before a single failure repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub check_problem: Option<HostCheckProblem>,
    /// macOS: the daemon outlived the login it started in (the window server restarted and
    /// the person logged in again), so nothing it starts can see or control the screen until
    /// it is restarted. The permissions are then `None`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_gui_session_lost: bool,
}

/// Why `cm-hostctl check` gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HostCheckProblem {
    /// The program could not be started.
    NotStarted,
    /// It did not answer in time; on macOS the permission query itself can hang.
    TimedOut,
    /// It ended without an answer that could be read.
    Unreadable,
}

/// Parameters of `mcp.setEnabled`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetMcpEnabled {
    pub server: String,
    /// Names one account, as `InstanceTarget` does.
    pub instance: String,
    pub enabled: bool,
}

/// A server to add in Claude Manager, with its secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum NewMcpTransport {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
    Sse {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

/// Parameters of `mcp.add`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NewMcpServer {
    pub name: String,
    pub transport: NewMcpTransport,
}

/// Names one server by its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct McpServerTarget {
    pub server: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn staleness_and_check_problems_are_left_out_until_they_happen() {
        let server = McpServer {
            id: "manual:tools".to_owned(),
            name: "tools".to_owned(),
            source: McpSource::Manual,
            transport: McpTransport::Http {
                url: "https://example.com".to_owned(),
                header_names: Vec::new(),
            },
            route: McpRoute::Direct,
            disabled_for: Vec::new(),
            problem: None,
            is_stale: false,
        };
        let wire = serde_json::to_value(&server).unwrap();
        assert!(wire.get("isStale").is_none(), "{wire}");
        assert_eq!(serde_json::from_value::<McpServer>(wire).unwrap(), server);
        let stale = McpServer {
            is_stale: true,
            ..server
        };
        assert_eq!(serde_json::to_value(&stale).unwrap()["isStale"], true);

        let status = HostControlStatus::default();
        let wire = serde_json::to_value(&status).unwrap();
        assert!(wire.get("checkProblem").is_none(), "{wire}");
        assert!(wire.get("isGuiSessionLost").is_none(), "{wire}");
        assert_eq!(
            serde_json::from_value::<HostControlStatus>(wire).unwrap(),
            status
        );
        let failing = HostControlStatus {
            check_problem: Some(HostCheckProblem::TimedOut),
            ..status
        };
        assert_eq!(
            serde_json::to_value(&failing).unwrap()["checkProblem"],
            json!("timedOut")
        );
        let lost = HostControlStatus {
            is_gui_session_lost: true,
            ..HostControlStatus::default()
        };
        assert_eq!(
            serde_json::to_value(&lost).unwrap()["isGuiSessionLost"],
            json!(true)
        );
        let older: HostControlStatus = serde_json::from_value(
            json!({"available": true, "screenRecording": null, "accessibility": null, "active": []}),
        )
        .unwrap();
        assert!(!older.is_gui_session_lost);
    }
}
