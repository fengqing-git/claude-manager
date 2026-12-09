//! The last check before anything is typed into a conversation's terminal (stage2.md, 誰執行效果):
//! a bracketed paste of text a person could type, or one of the keys the chat presses (Enter,
//! Esc, Shift+Tab, `1` for a dialog's first option). Anything else is refused, whatever asked
//! for it, so that nothing upstream can type a control sequence into the CLI. The check is the
//! engine's own (`cm_chat::watch::typed_bytes`); the tests below are the daemon's line.
//!
//! Apart from that, a 駕駛員's folder trust prompt gets the arrow keys and Enter from the runner
//! itself (`runner::lead_start`): fixed bytes by name, never text from anywhere.

use cm_chat::watch::{TypeRefused, typed_bytes as typed};

use crate::chat::runner::RoleLink;

/// The keys that answer a 駕駛員's folder trust prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrustKey {
    Up,
    Down,
    Enter,
}

/// Presses `key` in `terminal`.
pub(crate) fn press(terminal: Option<&RoleLink>, key: TrustKey) {
    use cm_chat_screen::input::{ARROW_DOWN, ARROW_UP, ENTER};
    let bytes: &'static [u8] = match key {
        TrustKey::Up => ARROW_UP,
        TrustKey::Down => ARROW_DOWN,
        TrustKey::Enter => ENTER,
    };
    if let Some(terminal) = terminal {
        terminal.write(bytes::Bytes::from_static(bytes));
    }
}

/// Types `text` into `terminal` once it passed [`typed`]; nothing reaches it otherwise.
pub(crate) fn type_into(terminal: Option<&RoleLink>, text: &str) -> Result<(), TypeRefused> {
    let bytes = typed(text)?;
    if let Some(terminal) = terminal {
        terminal.write(bytes);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use cm_proto::chat::limits::MAX_SEND_CHARS;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::chat_host::Owned;
    use crate::runtime::SessionInput;

    #[tokio::test]
    async fn only_what_passes_reaches_the_terminal_in_order() {
        let (input, mut typed_in) = mpsc::channel(16);
        let link = RoleLink::new(Owned {
            generation: 1,
            input,
            stop: CancellationToken::new(),
        });
        let paste = "\u{1b}[200~/model\u{1b}[201~";
        for (text, is_typed) in [
            (paste, true),
            ("\u{3}", false),
            ("\r", true),
            ("\u{1b}[200~a\u{1b}]52;c;aGk=\u{7}\u{1b}[201~", false),
            ("\u{1b}", true),
        ] {
            assert_eq!(type_into(Some(&link), text).is_ok(), is_typed, "{text:?}");
        }
        drop(link);
        let mut written = Vec::new();
        while let Some(input) = typed_in.recv().await {
            let SessionInput::Data(bytes) = input else {
                panic!("only data is written");
            };
            written.push(bytes);
        }
        assert_eq!(
            written,
            [
                Bytes::from(paste.as_bytes()),
                Bytes::from_static(b"\r"),
                Bytes::from_static(b"\x1b")
            ]
        );
    }

    const PASTE_START: &str = "\u{1b}[200~";
    const PASTE_END: &str = "\u{1b}[201~";
    /// A message, and the spaces the box gets around it.
    const MAX_PASTE_CHARS: usize = MAX_SEND_CHARS + 2;

    #[test]
    fn types_the_four_keys_the_chat_presses() {
        for key in ["\r", "\u{1b}", "\u{1b}[Z", "1"] {
            assert_eq!(typed(key).as_deref(), Ok(key.as_bytes()));
        }
    }

    #[test]
    fn types_a_paste_of_what_a_person_could_type() {
        for words in [
            "",
            "/model",
            "read @src/a.rs ",
            " !ls",
            "第一行\n第二行\ttab 😀",
        ] {
            let paste = format!("{PASTE_START}{words}{PASTE_END}");
            assert_eq!(typed(&paste).as_deref(), Ok(paste.as_bytes()), "{words:?}");
        }
    }

    #[test]
    fn refuses_every_other_shape() {
        for text in [
            "",
            "hello",
            "2",
            "11",
            "\r\r",
            "\r\n",
            "\u{3}",
            "\u{4}",
            "\u{1b}[A",
            "\u{1b}[Z\r",
            "\u{1b}[200~",
            "\u{1b}[200~words",
            "words\u{1b}[201~",
            " \u{1b}[200~a\u{1b}[201~",
            "\u{1b}[200~a\u{1b}[201~\r",
            "\u{1b}[200~a\u{1b}[201~b\u{1b}[201~",
            "\u{1b}[200~a\rb\u{1b}[201~",
            "\u{1b}[200~a\u{1b}b\u{1b}[201~",
            "\u{1b}[200~a\u{7f}\u{1b}[201~",
            "\u{1b}[200~a\u{9b}31m\u{1b}[201~",
            "\u{1b}[200~a\u{0}b\u{1b}[201~",
            "\u{1b}]52;c;aGk=\u{7}",
        ] {
            assert_eq!(typed(text), Err(TypeRefused::Shape), "{text:?}");
        }
    }

    #[test]
    fn refuses_a_paste_longer_than_any_message() {
        let longest = "x".repeat(MAX_PASTE_CHARS);
        assert!(typed(&format!("{PASTE_START}{longest}{PASTE_END}")).is_ok());
        assert_eq!(
            typed(&format!("{PASTE_START}{longest}x{PASTE_END}")),
            Err(TypeRefused::TooLong)
        );
    }
}
