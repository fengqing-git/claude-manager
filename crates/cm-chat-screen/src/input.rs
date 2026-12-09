//! What the app types into the terminal, byte for byte: the paste of `composerSend.ts` with the
//! sanitiser of `composerFiles.ts`, and the keys of `composerSend.ts`, `modeControl.ts`,
//! `modelDialog.ts` and `terminalConfirm.ts`.

use crate::js_text;

/// Sends what the box holds.
pub const ENTER: &[u8] = b"\r";
/// Closes the model dialog; anywhere else it would interrupt what runs.
pub const ESCAPE: &[u8] = b"\x1b";
/// Moves the permission mode one step along the CLI's cycle.
pub const SHIFT_TAB: &[u8] = b"\x1b[Z";
/// Answers a confirmation dialog with its option 1.
pub const CONFIRM: &[u8] = b"1";
/// Ctrl+B, which moves the running command or agent to the background.
pub const BACKGROUND: &[u8] = b"\x02";
/// Move a dialog's cursor: only ever typed into a 駕駛員's folder trust prompt
/// (`trust_prompt`), never at an engine's request.
pub const ARROW_UP: &[u8] = b"\x1b[A";
pub const ARROW_DOWN: &[u8] = b"\x1b[B";

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

/// `sanitizeForPaste`: the text a person could type. Control characters go, line feeds and tabs
/// stay, so nothing can end the bracketed paste or act as a key.
pub fn sanitize_for_paste(text: &str) -> String {
    text.chars()
        .filter(|&character| {
            !matches!(character, '\u{0}'..='\u{8}' | '\u{B}'..='\u{1F}' | '\u{7F}'..='\u{9F}')
        })
        .collect()
}

/// `typeIntoTerminal`: `text`, sanitised, as one bracketed paste.
pub fn bracketed_paste(text: &str) -> Vec<u8> {
    format!("{PASTE_START}{}{PASTE_END}", sanitize_for_paste(text)).into_bytes()
}

/// `asPrompt`: words opening the box with `!` or `#` would switch it to bash or memory mode; a
/// space in front keeps it a prompt. Sanitise first, so a dropped control character does not
/// hide the `!` behind it.
pub fn as_prompt(words: &str) -> String {
    let start = js_text::trim_start(words);
    if start.starts_with(['!', '#']) {
        format!(" {start}")
    } else {
        words.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paste(text: &str) -> String {
        String::from_utf8(bracketed_paste(text)).unwrap()
    }

    // composerFiles.test.ts
    #[test]
    fn keeps_text_and_line_breaks() {
        assert_eq!(
            sanitize_for_paste("第一行\n第二行\ttab"),
            "第一行\n第二行\ttab"
        );
    }

    #[test]
    fn removes_what_could_end_the_paste_or_act_as_a_key() {
        assert_eq!(sanitize_for_paste("a\u{1b}[201~b\u{3}c\rd"), "a[201~bcd");
    }

    #[test]
    fn removes_c1_controls_and_delete_but_nothing_past_them() {
        assert_eq!(
            sanitize_for_paste("a\u{7f}b\u{85}c\u{9b}31md\u{a0}e😀"),
            "abc31md\u{a0}e😀"
        );
    }

    // composerSend.test.ts
    #[test]
    fn pastes_words_and_commands_bracketed_as_the_app_does() {
        assert_eq!(paste("hello\nworld"), "\u{1b}[200~hello\nworld\u{1b}[201~");
        assert_eq!(paste("/compact"), "\u{1b}[200~/compact\u{1b}[201~");
        assert_eq!(
            paste("/cache/image.png"),
            "\u{1b}[200~/cache/image.png\u{1b}[201~"
        );
        assert_eq!(
            paste("read @src/auth.rs "),
            "\u{1b}[200~read @src/auth.rs \u{1b}[201~"
        );
        assert_eq!(
            paste("a\u{1b}[201~b"),
            "\u{1b}[200~a[201~b\u{1b}[201~",
            "the words cannot end the paste"
        );
    }

    #[test]
    fn puts_a_space_before_a_leading_bang_or_hash() {
        for (text, box_text) in [
            ("!rm -rf build", " !rm -rf build"),
            ("# keep answers short", " # keep answers short"),
            ("#1 is the bug", " #1 is the bug"),
            ("  !ls", " !ls"),
        ] {
            assert_eq!(as_prompt(text), box_text, "{text}");
        }
        assert_eq!(paste(&as_prompt("!ls")), "\u{1b}[200~ !ls\u{1b}[201~");
        // A control character the paste drops does not hide the `#` behind it.
        assert_eq!(
            paste(&as_prompt(&sanitize_for_paste("\u{7}#note"))),
            "\u{1b}[200~ #note\u{1b}[201~"
        );
    }

    #[test]
    fn leaves_a_bang_or_hash_that_does_not_open_the_box_as_written() {
        assert_eq!(as_prompt("fix #12 now!"), "fix #12 now!");
        assert_eq!(as_prompt("mail me@example.com"), "mail me@example.com");
    }

    // modelDialog.test.ts, modeControl.test.ts, terminalConfirm.ts
    #[test]
    fn types_the_keys_the_app_types() {
        assert_eq!(paste("/model"), "\u{1b}[200~/model\u{1b}[201~");
        assert_eq!(ENTER, b"\r");
        assert_eq!(ESCAPE, b"\x1b");
        assert_eq!(SHIFT_TAB, b"\x1b[Z");
        assert_eq!(CONFIRM, b"1");
    }
}
