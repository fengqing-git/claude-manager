//! What the program has drawn since the last resize.
//!
//! vt100 does not reflow: a resize cuts rows that are too wide and leaves everything where it
//! was. To tell that text from what the program draws afterwards, a copy of the terminal starts
//! at the resize with every cell holding a placeholder, with the cursor where the screen's is,
//! and gets the same bytes from then on. Where the cursor goes hardly depends on what the cells
//! hold, so whatever the program writes or erases lands in both, and a cell it never touched
//! again still holds the placeholder in the copy. A blank cell is no exception: xterm may have
//! reflowed text into it, so it counts as drawn only once the program wrote or erased it.
//!
//! vt100 cannot hand the copy the rest of the screen's state, so the copy starts only where that
//! state cannot matter: between escape sequences, with the cursor not waiting to wrap, outside
//! the alternate screen. A state it still lacks, such as a cursor saved before the resize or an
//! old character a VS16 widens, puts the two cursors apart, and the copy starts over. Until it
//! has started, nothing counts as redrawn.

use super::escape::EscapeState;
use super::rows;

/// What a cell of the copy holds until the program touches it: one column wide, and a character
/// no program has reason to write (a private use code point).
const PLACEHOLDER: char = '\u{10FFFD}';

pub(crate) enum Freshness {
    /// No resize yet, or nothing left on the screen from before the last one.
    Redrawn,
    /// Resized, waiting for a point where a copy can start in step with the screen.
    Waiting,
    /// The copy, all placeholders at its start and fed everything since.
    Tracking(Box<vt100::Parser>),
}

impl Freshness {
    /// Just after `screen` was resized; `stream` is where its parser stands.
    pub(crate) fn resized(screen: &vt100::Screen, stream: EscapeState) -> Self {
        Self::start(screen, stream)
    }

    /// After `screen` has processed `bytes`.
    pub(crate) fn follow(&mut self, screen: &vt100::Screen, bytes: &[u8], stream: EscapeState) {
        *self = match std::mem::replace(self, Self::Redrawn) {
            Self::Redrawn => Self::Redrawn,
            Self::Waiting => Self::start(screen, stream),
            Self::Tracking(mut copy) => {
                copy.process(bytes);
                if is_in_step(copy.screen(), screen) {
                    Self::Tracking(copy).settled(screen)
                } else {
                    Self::start(screen, stream)
                }
            }
        };
    }

    /// `rows::tail(screen, rows)` as far up from its last row as each row reads as it would with
    /// everything from before the last resize erased, and whether that is all of it.
    pub(crate) fn fresh_tail(&self, screen: &vt100::Screen, rows: usize) -> Option<(String, bool)> {
        match self {
            Self::Redrawn => Some((rows::tail(screen, rows), true)),
            Self::Waiting => None,
            Self::Tracking(copy) => rows::fresh_tail(screen, copy.screen(), rows),
        }
    }

    fn start(screen: &vt100::Screen, stream: EscapeState) -> Self {
        let (height, width) = screen.size();
        let (row, col) = screen.cursor_position();
        // A cursor past the last column waits to wrap, which no sequence can set.
        if stream != EscapeState::Ground || screen.alternate_screen() || col >= width.get() {
            return Self::Waiting;
        }
        let mut copy = vt100::Parser::new(height, width, 0);
        let placeholders: String =
            std::iter::repeat_n(PLACEHOLDER, usize::from(width.get())).collect();
        let mut start = String::new();
        for row in 1..=height.get() {
            start.push_str(&format!("\x1b[{row};1H{placeholders}"));
        }
        start.push_str(&format!(
            "\x1b[{};{}H",
            u32::from(row) + 1,
            u32::from(col) + 1
        ));
        copy.process(start.as_bytes());
        if !is_in_step(copy.screen(), screen) {
            return Self::Waiting;
        }
        Self::Tracking(Box::new(copy)).settled(screen)
    }

    /// Lets the copy go once every cell matches it, written spaces included: from then on both
    /// get the same bytes and stay the same.
    fn settled(self, screen: &vt100::Screen) -> Self {
        match &self {
            Self::Tracking(copy) if holds_the_same(copy.screen(), screen) => Self::Redrawn,
            _ => self,
        }
    }
}

fn is_in_step(copy: &vt100::Screen, screen: &vt100::Screen) -> bool {
    copy.cursor_position() == screen.cursor_position()
        && copy.alternate_screen() == screen.alternate_screen()
}

/// Text from before the resize is usually at the top, so this tends to stop at the first row.
fn holds_the_same(copy: &vt100::Screen, screen: &vt100::Screen) -> bool {
    let (height, width) = screen.size();
    (0..height.get()).all(|row| {
        (0..width.get()).all(|col| {
            copy.cell(row, col).map(vt100::Cell::contents)
                == screen.cell(row, col).map(vt100::Cell::contents)
        })
    })
}
