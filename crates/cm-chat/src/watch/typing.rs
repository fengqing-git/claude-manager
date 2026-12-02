//! The bytes a conversation's `Request::Type` puts into the terminal, checked once more: only a
//! bracketed paste of text a person could type, or one of the keys the chat presses.

use cm_chat_proto::limits::MAX_SEND_CHARS;
use cm_chat_screen::input::{self, BACKGROUND, CONFIRM, ENTER, ESCAPE, SHIFT_TAB};

const PASTE_START: &str = "\u{1b}[200~";
const PASTE_END: &str = "\u{1b}[201~";
/// A message, and the spaces the box gets around it.
const MAX_PASTE_CHARS: usize = MAX_SEND_CHARS + 2;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TypeRefused {
    #[error("only a bracketed paste of plain text or a key the chat presses is typed")]
    Shape,
    #[error("a paste of more than {MAX_PASTE_CHARS} characters is not typed")]
    TooLong,
}

/// What to write to the terminal for `text`, as the engine asked; refused when it is anything
/// else, so a fault upstream cannot type a control sequence.
pub fn typed_bytes(text: &str) -> Result<Vec<u8>, TypeRefused> {
    for key in [ENTER, ESCAPE, SHIFT_TAB, CONFIRM, BACKGROUND] {
        if text.as_bytes() == key {
            return Ok(key.to_vec());
        }
    }
    let pasted = text
        .strip_prefix(PASTE_START)
        .and_then(|rest| rest.strip_suffix(PASTE_END))
        .ok_or(TypeRefused::Shape)?;
    if input::sanitize_for_paste(pasted) != pasted {
        return Err(TypeRefused::Shape);
    }
    if pasted.chars().count() > MAX_PASTE_CHARS {
        return Err(TypeRefused::TooLong);
    }
    Ok(input::bracketed_paste(pasted))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_the_keys_the_chat_presses_as_they_are() {
        for key in ["\r", "\u{1b}", "\u{1b}[Z", "1", "\u{2}"] {
            assert_eq!(typed_bytes(key).as_deref(), Ok(key.as_bytes()));
        }
    }

    #[test]
    fn types_a_paste_of_plain_text_through_the_screen_crates_sanitiser() {
        let paste = "\u{1b}[200~read @src/a.rs\nsecond\tline 你好 \u{1b}[201~";
        assert_eq!(typed_bytes(paste).as_deref(), Ok(paste.as_bytes()));
        assert_eq!(
            typed_bytes("\u{1b}[200~\u{1b}[201~").as_deref(),
            Ok(b"\x1b[200~\x1b[201~".as_slice())
        );
    }

    #[test]
    fn refuses_anything_else() {
        for text in [
            "",
            "hello",
            "\u{3}",
            "\r\r",
            "2",
            "\u{1b}[A",
            "\u{1b}[200~words",
            "\u{1b}[200~a\u{1b}[201~b\u{1b}[201~",
            "\u{1b}[200~a\rb\u{1b}[201~",
            "\u{1b}[200~a\u{7f}\u{1b}[201~",
            "\u{1b}[200~a\u{9b}31m\u{1b}[201~",
        ] {
            assert_eq!(typed_bytes(text), Err(TypeRefused::Shape), "{text:?}");
        }
    }

    #[test]
    fn refuses_a_paste_longer_than_any_message() {
        let words = "x".repeat(MAX_PASTE_CHARS);
        assert!(typed_bytes(&format!("{PASTE_START}{words}{PASTE_END}")).is_ok());
        assert_eq!(
            typed_bytes(&format!("{PASTE_START}{words}x{PASTE_END}")),
            Err(TypeRefused::TooLong)
        );
    }
}
