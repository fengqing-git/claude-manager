//! What a phone types into a terminal, at the last moment before it goes: the switches as they
//! are now and what the session was given, the opening still followed, the `claude` the phone's
//! screen shows still the one there, and the computer not reading the screen itself. A key goes
//! as the fixed bytes of its name, in the cursor key mode the terminal is in; text goes as one
//! bracketed paste with control characters taken out, never while the program has bracketed
//! paste off. Nothing else is ever written: no resize, no signal, no picture, no clipboard.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_chat_screen::input::{ENTER, bracketed_paste};
use cm_remote::api::limits::TERMINAL_SCREEN_WAIT;
use cm_remote::api::{
    ApiError, BusyReason, CHAT_TERMINAL, Method, Missing, PhoneFeature, PressTerminalKeys,
    SendToTerminal,
};
use tokio::sync::mpsc;

use super::backlog::Modes;
use super::opening::Opening;
use crate::remote::api::gate;
use crate::remote::api::session::{Allowed, Given, allowed_now, given_now};
use crate::runtime::SessionInput;

/// Between a paste and its Enter, as the chat's own typing waits.
const ENTER_AFTER_PASTE: Duration = Duration::from_millis(100);

/// What a write into one opening checks against.
pub(crate) struct Typist {
    pub(crate) opening: Arc<Opening>,
    pub(crate) allowed: Allowed,
    pub(crate) given: Given,
}

fn busy(reason: BusyReason) -> ApiError {
    ApiError::Busy { reason }
}

impl Typist {
    /// The switches as they are now, what the session was given, and the opening still open.
    fn check(&self) -> Result<(), ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::PressTerminalKeys)?;
        if !given_now(&self.given).has_feature(PhoneFeature::ChatTerminal) {
            return Err(ApiError::Unsupported {
                what: CHAT_TERMINAL.to_owned(),
            });
        }
        if self.opening.backlog().is_closed() {
            return Err(ApiError::NotFound {
                what: Missing::Terminal,
            });
        }
        Ok(())
    }

    /// Refused at once when the phone's screen is of another `claude` than the copy's: waiting
    /// for the screen would not change that.
    fn check_generation(&self, generation: u64) -> Result<(), ApiError> {
        if self.opening.backlog().modes.generation == generation {
            Ok(())
        } else {
            Err(busy(BusyReason::TerminalChanged))
        }
    }

    /// Waits while the computer reads the screen for something under way, at most
    /// [`TERMINAL_SCREEN_WAIT`].
    async fn after_screen(&self) -> Result<(), ApiError> {
        let mut hold = self.opening.host().tap.screen_hold();
        let wait = async {
            while *hold.borrow_and_update() {
                if hold.changed().await.is_err() {
                    break;
                }
            }
        };
        tokio::time::timeout(TERMINAL_SCREEN_WAIT, wait)
            .await
            .map_err(|_| busy(BusyReason::ScreenBusy))
    }

    /// The terminal's input while `generation` is the one in it and the one the phone was shown.
    fn input(&self, generation: u64) -> Result<(mpsc::Sender<SessionInput>, Modes), ApiError> {
        let modes = self.opening.backlog().modes;
        if modes.generation != generation {
            return Err(busy(BusyReason::TerminalChanged));
        }
        let state = self.opening.host().lock();
        state
            .terminal
            .as_ref()
            .filter(|role| role.generation == generation)
            .and_then(|role| role.controls.as_ref())
            .map(|controls| (controls.input.clone(), modes))
            .ok_or_else(|| busy(BusyReason::TerminalChanged))
    }

    async fn write(input: &mpsc::Sender<SessionInput>, bytes: Vec<u8>) -> Result<(), ApiError> {
        let sent = input.send(SessionInput::Data(Bytes::from(bytes)));
        match tokio::time::timeout(TERMINAL_SCREEN_WAIT, sent).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(busy(BusyReason::TerminalChanged)),
            Err(_) => Err(busy(BusyReason::ScreenBusy)),
        }
    }

    /// `chatTerminal.keys`; keys sent again with an `n` already taken are not pressed again.
    /// Returns how many keys went in.
    pub(crate) async fn press(&self, request: &PressTerminalKeys) -> Result<usize, ApiError> {
        self.check()?;
        if request.n <= self.opening.backlog().last_keys {
            return Ok(0);
        }
        self.check_generation(request.generation)?;
        self.after_screen().await?;
        self.check()?;
        let (input, modes) = self.input(request.generation)?;
        let bytes: Vec<u8> = request
            .keys
            .iter()
            .flat_map(|key| key.bytes(modes.is_application_cursor))
            .copied()
            .collect();
        Self::write(&input, bytes).await?;
        {
            let mut backlog = self.opening.backlog();
            backlog.last_keys = backlog.last_keys.max(request.n);
        }
        self.opening.seat.typed();
        Ok(request.keys.len())
    }

    /// `chatTerminal.send`: the text pasted whole, then Enter when asked.
    pub(crate) async fn send(&self, request: &SendToTerminal) -> Result<(), ApiError> {
        self.check()?;
        self.check_generation(request.generation)?;
        self.after_screen().await?;
        self.check()?;
        let (input, modes) = self.input(request.generation)?;
        if !modes.is_bracketed_paste {
            return Err(busy(BusyReason::NoPaste));
        }
        Self::write(&input, bracketed_paste(&request.text)).await?;
        self.opening.seat.typed();
        if request.enter {
            tokio::time::sleep(ENTER_AFTER_PASTE).await;
            self.check()?;
            let (input, _) = self.input(request.generation)?;
            Self::write(&input, ENTER.to_vec()).await?;
        }
        Ok(())
    }
}

/// The size class of a text sent, for the audit log: 1 up to 100 characters, 2 up to 1,000, 3
/// up to 10,000, 4 beyond.
pub(crate) fn size_class(text: &str) -> u64 {
    match text.chars().count() {
        0..=100 => 1,
        101..=1_000 => 2,
        1_001..=10_000 => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_logged_by_its_size_alone() {
        assert_eq!(size_class("ls"), 1);
        assert_eq!(size_class(&"字".repeat(100)), 1);
        assert_eq!(size_class(&"字".repeat(101)), 2);
        assert_eq!(size_class(&"x".repeat(10_000)), 3);
        assert_eq!(size_class(&"x".repeat(10_001)), 4);
    }
}
