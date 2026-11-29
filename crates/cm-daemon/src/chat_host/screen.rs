//! The size of a held chat's terminal, the vt100 base screen that takes the oldest output once
//! the terminal log is full, and cutting output into pieces that end between characters (the
//! app's xterm drops a character split across two writes).

use cm_chat_screen::{MAX_SIDE, Screen, SizeError, incomplete_utf8_tail};
use cm_proto::TtySize;

/// Rows the base screen keeps above its top.
pub(crate) const SCROLLBACK_ROWS: usize = 1000;
/// Largest piece of output handed on at once.
pub(crate) const MAX_CHUNK: usize = 64 * 1024;

/// A terminal's size: 1 to [`MAX_SIDE`] columns and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalSize {
    cols: u16,
    rows: u16,
}

impl TerminalSize {
    pub(crate) fn new(cols: u16, rows: u16) -> Result<Self, SizeError> {
        let sides = 1..=MAX_SIDE;
        if sides.contains(&cols) && sides.contains(&rows) {
            Ok(Self { cols, rows })
        } else {
            Err(SizeError::OutOfRange { cols, rows })
        }
    }

    pub(crate) fn cols(self) -> u16 {
        self.cols
    }

    pub(crate) fn rows(self) -> u16 {
        self.rows
    }
}

impl TryFrom<TtySize> for TerminalSize {
    type Error = SizeError;

    fn try_from(size: TtySize) -> Result<Self, SizeError> {
        Self::new(size.cols, size.rows)
    }
}

impl From<TerminalSize> for TtySize {
    fn from(size: TerminalSize) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
        }
    }
}

/// What the output the terminal log no longer keeps drew.
pub(crate) struct BaseScreen {
    screen: Screen,
    size: TerminalSize,
}

impl BaseScreen {
    pub(crate) fn new(size: TerminalSize) -> Self {
        let screen = Screen::with_scrollback(size.cols, size.rows, SCROLLBACK_ROWS)
            .expect("a TerminalSize is within the screen's limits");
        Self { screen, size }
    }

    pub(crate) fn size(&self) -> TerminalSize {
        self.size
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        self.screen.feed(bytes);
    }

    pub(crate) fn resize(&mut self, size: TerminalSize) {
        self.screen
            .resize(size.cols, size.rows)
            .expect("a TerminalSize is within the screen's limits");
        self.size = size;
    }

    /// See [`Screen::unfinished_sequence_start`].
    pub(crate) fn unfinished_sequence_start(&self, bytes: &[u8]) -> Option<usize> {
        self.screen.unfinished_sequence_start(bytes)
    }

    /// Bytes that draw this screen into a fresh terminal of its size; see [`Screen::snapshot`].
    pub(crate) fn snapshot(&self) -> Vec<u8> {
        self.screen.snapshot()
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.screen.tail(usize::MAX)
    }
}

/// How much of `bytes`, at most `max`, ends between characters: all of them when they fit,
/// otherwise up to three bytes less than `max`.
pub(crate) fn chunk_end(bytes: &[u8], max: usize) -> usize {
    if bytes.len() <= max {
        bytes.len()
    } else {
        max - incomplete_utf8_tail(&bytes[..max])
    }
}

/// `bytes` in pieces of at most `max` (4 or more), each ending between characters when
/// `bytes` itself does.
pub(crate) fn chunks(bytes: &[u8], max: usize) -> impl Iterator<Item = &[u8]> {
    let max = max.max(4);
    let mut rest = bytes;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (piece, after) = rest.split_at(chunk_end(rest, max));
        rest = after;
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_sizes_a_screen_takes() {
        assert!(TerminalSize::new(80, 24).is_ok());
        assert!(TerminalSize::new(MAX_SIDE, 1).is_ok());
        for (cols, rows) in [(0, 24), (80, 0), (MAX_SIDE + 1, 24)] {
            assert_eq!(
                TerminalSize::new(cols, rows),
                Err(SizeError::OutOfRange { cols, rows })
            );
        }
        let size = TerminalSize::try_from(TtySize {
            cols: 100,
            rows: 30,
        })
        .unwrap();
        assert_eq!(
            TtySize::from(size),
            TtySize {
                cols: 100,
                rows: 30
            }
        );
    }

    #[test]
    fn cuts_pieces_between_characters() {
        let text = "ab中文😀e\u{301}".repeat(50);
        for max in [4, 5, 7, 64, 1000] {
            let pieces: Vec<&[u8]> = chunks(text.as_bytes(), max).collect();
            assert_eq!(pieces.concat(), text.as_bytes(), "{max}");
            for piece in &pieces {
                assert!(piece.len() <= max && !piece.is_empty(), "{max}");
                assert!(std::str::from_utf8(piece).is_ok(), "{max}: {piece:?}");
            }
        }
        assert_eq!(chunk_end("中".as_bytes(), 2), 0);
        assert_eq!(chunks(b"", 10).count(), 0);
    }

    #[test]
    fn hands_on_bytes_that_are_no_text_as_they_are() {
        let bytes = [b'a', 0xff, 0xfe, 0x80, b'b', 0xc3];
        let pieces: Vec<&[u8]> = chunks(&bytes, 4).collect();
        assert_eq!(pieces.concat(), bytes);
    }
}
