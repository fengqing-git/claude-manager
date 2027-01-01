//! Our own MCP programs as the fake guest runs them, in a Linux with no MCP servers of its own.

use serde_json::{Value, json};

use crate::{MCP_ACCOUNT, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION};

/// How a hub is told what to listen for; other lines refuse a connection.
const LISTEN: &[u8] = b"{\"listen\":";

#[derive(Debug)]
pub(super) enum McpProgram {
    /// `cm-mcp hub`: up until its input ends, listening for nothing. First it asks for the
    /// connections it was given (`GuestOs::mcp_asks`), one line each.
    Hub(String),
    /// `cm-mcp attach`: up until its input ends, with nobody on its connection.
    Attach,
    /// Says this once its input ended, whatever that was.
    Answer(String),
}

impl McpProgram {
    /// The one that `argv` runs, as `user`; a hub asks for the connections `asks`.
    pub(super) fn start(argv: &[String], user: &str, asks: &[Value]) -> Option<Self> {
        let words: Vec<&str> = argv.iter().map(String::as_str).collect();
        let answer = match words.as_slice() {
            [MCP_BRIDGE, "hub"] => {
                let asks = asks.iter().map(|ask| format!("{ask}\n"));
                return Some(Self::Hub(asks.collect()));
            }
            [MCP_BRIDGE, "attach", _, _] => return Some(Self::Attach),
            [MCP_BRIDGE, "write-config", name] => {
                format!("/home/{user}/.cache/cm-mcp/configs/{name}.json\n")
            }
            [MCP_REGISTRATION] => json!({"registered": 0, "conflicts": 0}).to_string(),
            [MCP_ACCOUNT] => {
                json!({"version": 1, "ok": true, "servers": [], "complete": true}).to_string()
            }
            // One line for each file it looks at: none is there.
            [MCP_FILES] => "-\n".repeat(5),
            _ => return None,
        };
        Some(Self::Answer(answer))
    }

    pub(super) fn is_attach(&self) -> bool {
        matches!(self, Self::Attach)
    }

    /// What it says as it starts.
    pub(super) fn greeting(&self) -> String {
        match self {
            Self::Hub(asks) => format!("{{\"ready\":1}}\n{asks}"),
            Self::Attach | Self::Answer(_) => String::new(),
        }
    }

    /// What it writes back for `data`, the next bytes on its input.
    pub(super) fn hear(&self, data: &[u8]) -> Vec<u8> {
        match self {
            Self::Hub(_) => {
                let asked = data.windows(LISTEN.len()).filter(|part| *part == LISTEN);
                b"{\"listening\":{}}\n".repeat(asked.count())
            }
            Self::Attach | Self::Answer(_) => Vec::new(),
        }
    }

    /// What it says last, its input having ended.
    pub(super) fn end(self) -> String {
        match self {
            Self::Hub(_) | Self::Attach => String::new(),
            Self::Answer(answer) => answer,
        }
    }
}
