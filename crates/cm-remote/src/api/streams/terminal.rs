//! A session's terminal streams (`chatTerminal.open`): one subscription per open terminal, at
//! most [`MAX_SESSION_TERMINALS`] of them.

use cm_chat_proto::ChatRef;
use cm_chat_proto::limits::is_valid_key;

use super::{Stream, Streams, next_event};
use crate::api::codec::{self, EncodeError};
use crate::api::error::{ApiError, BusyReason, Missing};
use crate::api::event::Watching;
use crate::api::limits::MAX_SESSION_TERMINALS;
use crate::api::terminal::{TerminalEndReason, TerminalEvent, TerminalOpened, TerminalOpening};
use crate::channel::{Message, SubscriptionId};

#[derive(Debug)]
pub(super) struct TerminalStream {
    chat: ChatRef,
    stream: Stream,
}

/// A terminal whose stream the session ended, and the event that says so.
#[derive(Debug)]
pub struct EndedTerminal {
    pub terminal: String,
    pub event: Message,
}

impl Streams {
    /// Whether the terminal of `chat` may be opened: it is open already, or there is room for
    /// one more.
    pub fn check_terminal(&self, chat: &ChatRef) -> Result<(), ApiError> {
        let is_open = self.terminals.values().any(|open| open.chat == *chat);
        if is_open || self.terminals.len() < MAX_SESSION_TERMINALS {
            Ok(())
        } else {
            Err(ApiError::Busy {
                reason: BusyReason::Terminals,
            })
        }
    }

    /// Follows the terminal the computer opened for `chat`. The same terminal again keeps its
    /// subscription and numbering; another one for the same conversation takes its place.
    pub fn open_terminal(
        &mut self,
        chat: ChatRef,
        opening: TerminalOpening,
    ) -> Result<TerminalOpened, ApiError> {
        if !is_valid_key(&opening.terminal) {
            return Err(ApiError::Internal);
        }
        self.terminals
            .retain(|terminal, open| open.chat != chat || *terminal == opening.terminal);
        let stream = match self.terminals.get(&opening.terminal) {
            Some(open) => open.stream,
            None if self.terminals.len() >= MAX_SESSION_TERMINALS => {
                return Err(ApiError::Busy {
                    reason: BusyReason::Terminals,
                });
            }
            None => {
                let stream = self.allocate();
                self.terminals
                    .insert(opening.terminal.clone(), TerminalStream { chat, stream });
                stream
            }
        };
        Ok(TerminalOpened::of(opening, stream.id, stream.next))
    }

    /// Where a terminal's stream goes on from after `chatTerminal.resync`.
    pub fn resync_terminal(&self, terminal: &str) -> Result<Watching, ApiError> {
        let open = self.terminals.get(terminal).ok_or(ApiError::NotFound {
            what: Missing::Terminal,
        })?;
        Ok(Watching {
            subscription: open.stream.id.0,
            sequence: open.stream.next,
        })
    }

    pub fn close_terminal(&mut self, terminal: &str) -> Option<SubscriptionId> {
        self.terminals.remove(terminal).map(|open| open.stream.id)
    }

    pub fn is_terminal_open(&self, terminal: &str) -> bool {
        self.terminals.contains_key(terminal)
    }

    /// The terminals open, by id.
    pub fn open_terminals(&self) -> impl Iterator<Item = &str> {
        self.terminals.keys().map(String::as_str)
    }

    /// The message to send, unless the session does not follow the terminal. After `ended` it
    /// follows it no more.
    pub fn terminal_event(
        &mut self,
        terminal: &str,
        event: &TerminalEvent,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(open) = self.terminals.get_mut(terminal) else {
            return Ok(None);
        };
        let body = codec::encode(event)?;
        let message = next_event(&mut open.stream, body);
        if event.is_ended() {
            self.terminals.remove(terminal);
        }
        Ok(Some(message))
    }

    /// Ends every open terminal's stream with `reason`: the events to send, and the terminals
    /// whose following to stop.
    pub fn end_terminals(
        &mut self,
        reason: TerminalEndReason,
    ) -> Result<Vec<EndedTerminal>, EncodeError> {
        let body = codec::encode(&TerminalEvent::Ended { reason })?;
        Ok(self
            .terminals
            .drain()
            .map(|(terminal, mut open)| EndedTerminal {
                terminal,
                event: next_event(&mut open.stream, body.clone()),
            })
            .collect())
    }
}
