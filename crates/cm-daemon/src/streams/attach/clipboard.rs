//! What programs in Linux copy (OSC 52, picked out of the output by cm-guest): whether it
//! reaches the client's clipboard, or the client's terminal as the bytes the program wrote.
//!
//! - A client that did not attach with `clipboard`, or the `copyFromLinux` preference being
//!   off, gets the bytes in the output, as if nothing had looked at them.
//! - Otherwise the text goes to the client only within [`INPUT_WINDOW`] of the client's own
//!   input to this session (keys, pastes, mouse and focus reports alike, but not what its
//!   terminal answers a program by itself), at most [`BURST`] in a row and one per [`REFILL`]
//!   after that. Anything else is dropped: a copy the person did not just ask for reaches
//!   neither the clipboard nor the terminal.
//! - What was copied is never logged, only its length.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cm_instance::ClipboardWrite;
use cm_model::Preferences;
use tokio::sync::watch;
use tokio::time::Instant;

use super::answers::is_only_answers;

/// How long after the person's last input a copy, or a sign-in page, is still theirs.
const INPUT_WINDOW: Duration = Duration::from_secs(10);
/// Copies in a row before the rate limit applies.
const BURST: u32 = 5;
/// One more copy is allowed after each interval: two a second.
const REFILL: Duration = Duration::from_millis(500);
/// The limit cm-guest applies (1 MiB), checked again here.
const MAX_TEXT: usize = cm_instance::MAX_CLIPBOARD_TEXT;

/// When the person last did something in the session; shared with the task reading the input.
#[derive(Debug, Clone, Default)]
pub(crate) struct LastInput(Arc<Mutex<Option<Instant>>>);

impl LastInput {
    /// The client sent `input`: the person's doing, unless it is only what their terminal
    /// answered a program.
    pub(crate) fn note(&self, input: &[u8]) {
        if !is_only_answers(input) {
            self.touch();
        }
    }

    pub(crate) fn touch(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    pub(crate) fn is_recent(&self, now: Instant) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|at| now.saturating_duration_since(at) <= INPUT_WINDOW)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Send the text for the client's clipboard.
    Copy(String),
    /// Send the original bytes as output.
    Show(Bytes),
    Drop,
}

pub(crate) struct ClipboardGate {
    is_supported: bool,
    preferences: watch::Receiver<Preferences>,
    input: LastInput,
    available: u32,
    refilled_at: Instant,
}

impl ClipboardGate {
    pub(crate) fn new(is_supported: bool, preferences: watch::Receiver<Preferences>) -> Self {
        Self {
            is_supported,
            preferences,
            input: LastInput::default(),
            available: BURST,
            refilled_at: Instant::now(),
        }
    }

    pub(crate) fn input(&self) -> LastInput {
        self.input.clone()
    }

    pub(crate) fn decide(&mut self, write: ClipboardWrite) -> Decision {
        let ClipboardWrite { text, raw } = write;
        if !self.is_supported || !self.preferences.borrow().copy_from_linux {
            return Decision::Show(raw);
        }
        let length = text.len();
        let now = Instant::now();
        let refused = if !self.input.is_recent(now) {
            Some("no recent input")
        } else if length > MAX_TEXT {
            Some("too long")
        } else if !self.take(now) {
            Some("too many copies")
        } else {
            None
        };
        if let Some(reason) = refused {
            tracing::debug!(reason, length, "dropped a copy from Linux");
            return Decision::Drop;
        }
        tracing::debug!(length, "sending a copy from Linux to the client");
        Decision::Copy(text)
    }

    fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.refilled_at);
        let earned = u32::try_from(elapsed.as_nanos() / REFILL.as_nanos()).unwrap_or(u32::MAX);
        if earned > 0 {
            self.available = self.available.saturating_add(earned).min(BURST);
            self.refilled_at = if self.available == BURST {
                now
            } else {
                self.refilled_at + REFILL * earned
            };
        }
        if self.available == 0 {
            return false;
        }
        self.available -= 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    fn write(text: &str) -> ClipboardWrite {
        ClipboardWrite {
            text: text.to_owned(),
            raw: Bytes::from(format!("<{text}>")),
        }
    }

    fn gate(is_supported: bool) -> (ClipboardGate, watch::Sender<Preferences>) {
        let preferences = watch::Sender::new(Preferences::default());
        (
            ClipboardGate::new(is_supported, preferences.subscribe()),
            preferences,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn clients_without_the_capability_see_the_bytes() {
        let (mut gate, _preferences) = gate(false);
        gate.input().touch();
        assert_eq!(
            gate.decide(write("a")),
            Decision::Show(Bytes::from_static(b"<a>"))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn turning_the_preference_off_shows_the_bytes_at_once() {
        let (mut gate, preferences) = gate(true);
        gate.input().touch();
        assert_eq!(gate.decide(write("a")), Decision::Copy("a".into()));
        preferences.send_modify(|preferences| preferences.copy_from_linux = false);
        assert_eq!(
            gate.decide(write("b")),
            Decision::Show(Bytes::from_static(b"<b>"))
        );
        preferences.send_modify(|preferences| preferences.copy_from_linux = true);
        assert_eq!(gate.decide(write("c")), Decision::Copy("c".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn copies_need_recent_input() {
        let (mut gate, _preferences) = gate(true);
        assert_eq!(gate.decide(write("never typed")), Decision::Drop);
        gate.input().touch();
        advance(INPUT_WINDOW).await;
        assert_eq!(
            gate.decide(write("just in time")),
            Decision::Copy("just in time".into())
        );
        advance(Duration::from_millis(1)).await;
        assert_eq!(gate.decide(write("too late")), Decision::Drop);
        gate.input().touch();
        assert_eq!(gate.decide(write("again")), Decision::Copy("again".into()));
    }

    /// Any program can have the terminal answer it, whoever is there.
    #[tokio::test(start_paused = true)]
    async fn what_the_terminal_answers_by_itself_lets_no_copy_through() {
        let (mut gate, _preferences) = gate(true);
        let input = gate.input();
        for answer in [
            "\x1b[24;80R",
            "\x1b[?1;2c",
            "\x1b[?2026;2$y",
            "\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\",
            "\x1bP>|XTerm(390)\x1b\\",
        ] {
            input.note(answer.as_bytes());
            assert_eq!(gate.decide(write("a")), Decision::Drop, "{answer:?}");
        }
        input.note(b"\x1b[?1;2cy");
        assert_eq!(gate.decide(write("typed")), Decision::Copy("typed".into()));
    }

    /// They update the time as before: text picked with the mouse is copied when the button is
    /// let go, with no key pressed.
    #[tokio::test(start_paused = true)]
    async fn mouse_reports_still_count_as_input() {
        for report in ["\x1b[<0;10;5M", "\x1b[<0;10;5m", "\x1b[M #!"] {
            let (mut gate, _preferences) = gate(true);
            gate.input().note(report.as_bytes());
            let decision = gate.decide(write("picked"));
            assert_eq!(decision, Decision::Copy("picked".into()), "{report:?}");
        }
    }

    /// They update the time as before: the person came to the terminal, or left it.
    #[tokio::test(start_paused = true)]
    async fn focus_reports_still_count_as_input() {
        for report in ["\x1b[I", "\x1b[O"] {
            let (mut gate, _preferences) = gate(true);
            gate.input().note(report.as_bytes());
            let decision = gate.decide(write("a"));
            assert_eq!(decision, Decision::Copy("a".into()), "{report:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_text_over_the_limit() {
        let (mut gate, _preferences) = gate(true);
        gate.input().touch();
        let long = "a".repeat(MAX_TEXT + 1);
        assert_eq!(gate.decide(write(&long)), Decision::Drop);
        let longest = "a".repeat(MAX_TEXT);
        assert_eq!(gate.decide(write(&longest)), Decision::Copy(longest));
    }

    #[tokio::test(start_paused = true)]
    async fn limits_how_often_text_is_copied() {
        let (mut gate, _preferences) = gate(true);
        let input = gate.input();
        input.touch();
        for _ in 0..BURST {
            assert!(matches!(gate.decide(write("x")), Decision::Copy(_)));
        }
        assert_eq!(gate.decide(write("x")), Decision::Drop);
        advance(REFILL).await;
        input.touch();
        assert!(matches!(gate.decide(write("x")), Decision::Copy(_)));
        assert_eq!(gate.decide(write("x")), Decision::Drop);
        // A long pause earns the burst back, never more.
        advance(REFILL * 100).await;
        input.touch();
        for _ in 0..BURST {
            assert!(matches!(gate.decide(write("x")), Decision::Copy(_)));
        }
        assert_eq!(gate.decide(write("x")), Decision::Drop);
    }
}
