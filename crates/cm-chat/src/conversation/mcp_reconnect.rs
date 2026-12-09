//! Reconnecting an MCP server from the desktop's panel or a phone: the plugin runs the CLI's own
//! `/mcp reconnect` (`hooks/mcp.ts`) once the session is idle and answers with the CLI's words.
//! Its outcome says whether the CLI ran it; how each server then stands comes with the panel's
//! next reading of them.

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

    /// The plugin names to the CLI only a server the session knows: with no words of the CLI's,
    /// nothing ran.
    pub(super) fn mcp_reconnect_answered(&mut self, request_id: &str, text: &str) {
        let Some(index) = self
            .switches
            .reconnects
            .iter()
            .position(|reconnect| reconnect.request_id == request_id)
        else {
            return;
        };
        let result = if text.trim().is_empty() {
            SwitchResult::Failed { reason: None }
        } else {
            SwitchResult::Done
        };
        self.end_reconnect(index, result);
    }

    pub(super) fn mcp_reconnect_timed_out(&mut self, number: u32) {
        if let Some(index) = self
            .switches
            .reconnects
            .iter()
            .position(|reconnect| reconnect.number == number)
        {
            self.end_reconnect(index, SwitchResult::Unconfirmed);
        }
    }

    fn end_reconnect(&mut self, index: usize, result: SwitchResult) {
        let reconnect = self.switches.reconnects.remove(index);
        self.timers.cancel(Purpose::McpReconnect(reconnect.number));
        self.note_outcome(reconnect.key, DesktopSwitch::McpReconnect, result);
    }
}
