//! OSC 52 clipboard writes. Programs in Linux, Claude Code above all, copy by writing
//! `ESC ] 52 ; <selections> ; <base64 text> BEL` (or ST) to their terminal; inside tmux they
//! may wrap it in DCS passthrough: `ESC P tmux; ESC ESC ] 52 ; … BEL ESC \`.
//!
//! Only complete, well-formed writes with acceptable text are taken out of the output, keeping
//! the original bytes; the daemon decides whether they reach the host clipboard or the terminal
//! unchanged. Queries (a `?` anywhere) are always removed and never answered: the host
//! clipboard is never read. Anything else stays in the output exactly as it was.

use std::fmt;

use base64::Engine;
use base64::engine::general_purpose::STANDARD_PAD_INDIFFERENT;
use bytes::Bytes;

use super::{BEL, ESC, Prefix, Scan, starts_with};

const PLAIN: &[u8] = b"\x1b]52;";
const TMUX: &[u8] = b"\x1bPtmux;\x1b\x1b]52;";
/// Most text one write may carry, in bytes of UTF-8.
pub const MAX_CLIPBOARD_TEXT: usize = 1024 * 1024;
const MAX_SELECTIONS: usize = 16;
/// Longest sequence held back: the base64 of the longest text, plus room for the framing.
/// Anything longer passes through untouched.
const MAX_CLIPBOARD_SEQUENCE: usize = MAX_CLIPBOARD_TEXT.div_ceil(3) * 4 + 64;

/// A clipboard write from the guest.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardWrite {
    /// UTF-8, at most [`MAX_CLIPBOARD_TEXT`] bytes, no control characters other than tab and
    /// line breaks.
    pub text: String,
    /// The sequence as the program wrote it, to pass on unchanged when the text is not taken.
    pub raw: Bytes,
}

impl fmt::Debug for ClipboardWrite {
    // What was copied stays out of logs; only its size is shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClipboardWrite")
            .field("text_len", &self.text.len())
            .field("raw_len", &self.raw.len())
            .finish()
    }
}

/// Classifies the bytes at an ESC that is not a login link.
pub(super) fn scan(data: &[u8]) -> Scan {
    let mut is_partial = false;
    for (prefix, is_tmux) in [(PLAIN, false), (TMUX, true)] {
        match starts_with(data, prefix) {
            Prefix::Whole => return scan_body(data, prefix.len(), is_tmux),
            Prefix::Partial => is_partial = true,
            Prefix::Different => {}
        }
    }
    if is_partial {
        Scan::Incomplete
    } else {
        Scan::NotOurs
    }
}

fn scan_body(data: &[u8], body_start: usize, is_tmux: bool) -> Scan {
    // Inside tmux's passthrough every ESC is doubled, and the outer ST follows.
    let (after_bel, after_esc): (&[u8], &[u8]) = if is_tmux {
        (b"\x07\x1b\\", b"\x1b\x1b\\\x1b\\")
    } else {
        (b"\x07", b"\x1b\\")
    };
    let malformed = || {
        if is_tmux {
            // Not even the wrapped sequence may be taken for a plain one.
            Scan::Pass { length: body_start }
        } else {
            Scan::NotOurs
        }
    };
    for (offset, &byte) in data[body_start..].iter().enumerate() {
        let end = body_start + offset;
        if end >= MAX_CLIPBOARD_SEQUENCE {
            return Scan::Pass { length: end };
        }
        if is_body_byte(byte) {
            continue;
        }
        let terminator = match byte {
            BEL => after_bel,
            ESC => after_esc,
            _ => return malformed(),
        };
        return match starts_with(&data[end..], terminator) {
            Prefix::Whole => decide(&data[body_start..end], end + terminator.len()),
            Prefix::Partial => Scan::Incomplete,
            Prefix::Different => malformed(),
        };
    }
    Scan::Incomplete
}

/// Selections, separator, base64 or `?`, and the line breaks terminals ignore in a sequence
/// (`base64` wraps long output).
fn is_body_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b';' | b'?' | b'\n' | b'\r')
}

fn decide(body: &[u8], length: usize) -> Scan {
    match parse(body) {
        Parsed::Write(text) => Scan::Clipboard { length, text },
        Parsed::Query => {
            tracing::debug!("removed a clipboard query from the guest");
            Scan::Sequence { length, url: None }
        }
        Parsed::Rejected(reason) => {
            tracing::debug!(
                reason,
                length,
                "left a clipboard write from the guest in the output"
            );
            Scan::Pass { length }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Write(String),
    Query,
    Rejected(&'static str),
}

fn parse(body: &[u8]) -> Parsed {
    // Base64 never contains `?`, so this cannot hide a write.
    if body.contains(&b'?') {
        return Parsed::Query;
    }
    let Some(separator) = memchr::memchr(b';', body) else {
        return Parsed::Rejected("no text");
    };
    let (selections, payload) = (&body[..separator], &body[separator + 1..]);
    let is_selection = |byte: &u8| matches!(byte, b'c' | b'p' | b'q' | b's' | b'0'..=b'7');
    if selections.len() > MAX_SELECTIONS || !selections.iter().all(is_selection) {
        return Parsed::Rejected("unknown selection");
    }
    let payload: Vec<u8> = payload
        .iter()
        .copied()
        .filter(|byte| !matches!(byte, b'\n' | b'\r'))
        .collect();
    let Ok(decoded) = STANDARD_PAD_INDIFFERENT.decode(&payload) else {
        return Parsed::Rejected("not base64");
    };
    if decoded.is_empty() {
        return Parsed::Rejected("empty");
    }
    if decoded.len() > MAX_CLIPBOARD_TEXT {
        return Parsed::Rejected("too long");
    }
    let Ok(text) = String::from_utf8(decoded) else {
        return Parsed::Rejected("not UTF-8");
    };
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\t' | '\n' | '\r'))
    {
        return Parsed::Rejected("control characters");
    }
    Parsed::Write(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_writes_and_refuses_the_rest() {
        assert_eq!(parse(b"c;aGk="), Parsed::Write("hi".into()));
        assert_eq!(parse(b";aGk"), Parsed::Write("hi".into()));
        assert_eq!(parse(b"cps01;5L2g5aW9"), Parsed::Write("你好".into()));
        assert_eq!(parse(b"c;?"), Parsed::Query);
        assert_eq!(parse(b"?"), Parsed::Query);
        assert_eq!(parse(b"c"), Parsed::Rejected("no text"));
        assert_eq!(parse(b"x;aGk="), Parsed::Rejected("unknown selection"));
        assert_eq!(parse(b"c;"), Parsed::Rejected("empty"));
        assert_eq!(parse(b"c;a;b"), Parsed::Rejected("not base64"));
        assert_eq!(parse(b"c;/w=="), Parsed::Rejected("not UTF-8"));
        // NUL, ESC and DEL.
        for text in ["a\0b", "a\x1b[31mb", "a\x7f"] {
            let encoded = STANDARD_PAD_INDIFFERENT.encode(text);
            let body = format!("c;{encoded}");
            assert_eq!(
                parse(body.as_bytes()),
                Parsed::Rejected("control characters")
            );
        }
        let tabs = STANDARD_PAD_INDIFFERENT.encode("a\tb\r\nc");
        assert_eq!(
            parse(format!("c;{tabs}").as_bytes()),
            Parsed::Write("a\tb\r\nc".into())
        );
    }

    #[test]
    fn the_longest_text_fits_and_one_byte_more_does_not() {
        let longest = "a".repeat(MAX_CLIPBOARD_TEXT);
        let body = format!("c;{}", STANDARD_PAD_INDIFFERENT.encode(&longest));
        assert!(TMUX.len() + body.len() + 5 <= MAX_CLIPBOARD_SEQUENCE);
        assert_eq!(parse(body.as_bytes()), Parsed::Write(longest));
        let longer = "a".repeat(MAX_CLIPBOARD_TEXT + 1);
        let body = format!("c;{}", STANDARD_PAD_INDIFFERENT.encode(longer));
        assert_eq!(parse(body.as_bytes()), Parsed::Rejected("too long"));
    }

    #[test]
    fn debug_output_leaves_the_text_out() {
        let write = ClipboardWrite {
            text: "secret".into(),
            raw: Bytes::from_static(b"\x1b]52;c;c2VjcmV0\x07"),
        };
        let shown = format!("{write:?}");
        assert!(
            !shown.contains("secret") && !shown.contains("c2VjcmV0"),
            "{shown}"
        );
        assert!(shown.contains("text_len: 6"), "{shown}");
    }
}
