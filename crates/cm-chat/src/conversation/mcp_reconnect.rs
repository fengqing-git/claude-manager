//! Reconnecting an MCP server from the desktop's panel or a phone: the plugin runs the CLI's own
//! `/mcp reconnect` (`hooks/mcp.ts`) once the session is idle and answers with the CLI's words.
//! Its outcome says whether the servers asked for are connected now, by those words: the panel's
//! next reading of them may still be the one from before, and never names a server the session
//! does not know.

use cm_chat_proto::ChatCommandResult;

use super::desktop_command::{DesktopSwitch, SwitchResult};
use super::effects::CommandOutcome;
use super::timers::Purpose;
use super::{Conversation, Request};
use crate::wire::BridgeCommand;

/// The plugin waits for the session to be idle, and the CLI then dials the server: longer than
/// a switch waits.
const ANSWER_WAIT_MS: u64 = 60_000;

#[derive(Debug, Clone)]
pub(super) struct McpReconnecting {
    pub(super) key: String,
    request_id: String,
    number: u32,
}

/// Whether the CLI's words say that every server asked for is connected. For one it says
/// `Reconnected to x` (`Successfully reconnected to x` in older versions), for `all`
/// `Reconnected 1 of 2 MCP servers (…)`. What went wrong has words too (`Couldn't reconnect to x`,
/// `x needs sign-in. …`, `MCP server "x" not found`); there are none when the plugin did not name
/// the server to the CLI.
fn is_reconnected(text: &str) -> bool {
    let text = text.trim();
    let Some(rest) = text.strip_prefix("Reconnected ") else {
        return text == "No MCP servers need reconnecting"
            || text.starts_with("Successfully reconnected to ");
    };
    match *rest.split_whitespace().take(3).collect::<Vec<_>>() {
        [count, "of", all] if count.parse::<u32>().is_ok() => count == all,
        ["to", ..] => true,
        _ => false,
    }
}

impl Conversation {
    pub(super) fn reconnect_mcp(&mut self, key: &str, server: &str) -> CommandOutcome {
        let request_id = self.next_request_id("c");
        let number = self.switches.next_reconnect;
        self.switches.next_reconnect = number.wrapping_add(1);
        self.switches.reconnects.push(McpReconnecting {
            key: key.to_owned(),
            request_id: request_id.clone(),
            number,
        });
        self.request(Request::Bridge(BridgeCommand::ReconnectMcp {
            request_id,
            server: server.to_owned(),
        }));
        self.start_timer(Purpose::McpReconnect(number), ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn mcp_reconnect_answered(&mut self, request_id: &str, text: &str) {
        let Some(index) = self
            .switches
            .reconnects
            .iter()
            .position(|reconnect| reconnect.request_id == request_id)
        else {
            return;
        };
        let result = if is_reconnected(text) {
            SwitchResult::Done
        } else {
            SwitchResult::Failed { reason: None }
        };
        self.end_reconnect(index, result);
    }

    /// A turn may hold the reconnect back for longer than this: what the CLI says after it still
    /// counts.
    pub(super) fn mcp_reconnect_timed_out(&mut self, number: u32) {
        let late = self
            .switches
            .reconnects
            .iter()
            .find(|reconnect| reconnect.number == number);
        if let Some(key) = late.map(|reconnect| reconnect.key.clone()) {
            self.note_outcome(key, DesktopSwitch::McpReconnect, SwitchResult::Unconfirmed);
        }
    }

    fn end_reconnect(&mut self, index: usize, result: SwitchResult) {
        let reconnect = self.switches.reconnects.remove(index);
        self.timers.cancel(Purpose::McpReconnect(reconnect.number));
        self.note_outcome(reconnect.key, DesktopSwitch::McpReconnect, result);
    }
}
