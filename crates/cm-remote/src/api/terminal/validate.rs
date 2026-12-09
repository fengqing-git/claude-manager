//! How the computer reads a phone's requests about a terminal: strictly, and only from a session
//! `computer.get` gave [`PhoneFeature::ChatTerminal`]. Whether the terminal is this session's,
//! and of the generation named, the computer checks itself.

use cm_chat_proto::limits::{MAX_SEND_CHARS, is_valid_key};

use super::request::{
    CloseChatTerminal, OpenChatTerminal, PressTerminalKeys, ResyncChatTerminal, SendToTerminal,
};
use crate::api::chat::{check_chat, parse_about_chat};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::computer::PhoneFeature;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::MAX_TERMINAL_KEYS;

/// What `unsupported` names for a session not given the terminal.
pub const CHAT_TERMINAL: &str = "chatTerminal";
/// What `unsupported` names for a conversation whose terminal the computer does not hold: one
/// Claude Code runs in the account's Linux itself.
pub const NOT_HOSTED: &str = "notHosted";

fn check(holds: bool, field: &str) -> Result<(), ApiError> {
    if holds {
        Ok(())
    } else {
        Err(ApiError::invalid(field))
    }
}

fn require_terminal(granted: &Granted) -> Result<(), ApiError> {
    if granted.has_feature(PhoneFeature::ChatTerminal) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CHAT_TERMINAL))
    }
}

fn check_terminal(terminal: &str) -> Result<(), ApiError> {
    check(is_valid_key(terminal), "terminal")
}

impl PhoneRequest for OpenChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let open: Self = parse_about_chat(body)?;
        check_chat(&open.chat)?;
        require_terminal(granted)?;
        Ok(open)
    }
}

impl PhoneRequest for CloseChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let close: Self = parse(body)?;
        check_terminal(&close.terminal)?;
        require_terminal(granted)?;
        Ok(close)
    }
}

impl PhoneRequest for ResyncChatTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let resync: Self = parse(body)?;
        check_terminal(&resync.terminal)?;
        require_terminal(granted)?;
        Ok(resync)
    }
}

impl PhoneRequest for PressTerminalKeys {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let press: Self = parse(body)?;
        check_terminal(&press.terminal)?;
        check(press.n >= 1, "n")?;
        check(!press.keys.is_empty(), "keys")?;
        if press.keys.len() > MAX_TERMINAL_KEYS {
            return Err(ApiError::too_large("keys", MAX_TERMINAL_KEYS).into());
        }
        require_terminal(granted)?;
        Ok(press)
    }
}

impl PhoneRequest for SendToTerminal {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let send: Self = parse(body)?;
        check_terminal(&send.terminal)?;
        check(is_valid_key(&send.key), "key")?;
        check(!send.text.is_empty(), "text")?;
        if send.text.chars().count() > MAX_SEND_CHARS {
            return Err(ApiError::too_large("text", MAX_SEND_CHARS).into());
        }
        require_terminal(granted)?;
        Ok(send)
    }
}
