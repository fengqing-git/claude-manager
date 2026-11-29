//! Questions asked before a session starts, such as whether to share the folder, taken back
//! off the screen once the session can begin: they would otherwise sit above Claude, and come
//! back under the shell's history when its fullscreen interface ends.

use std::io::{self, IsTerminal, Write};

use crossterm::cursor::{MoveToColumn, MoveUp};
use crossterm::queue;
use crossterm::terminal::{Clear, ClearType};
use unicode_width::UnicodeWidthStr;

use super::prompt::{is_yes, prompt_line};

const FALLBACK_COLUMNS: u16 = 80;

/// The rows the questions and their answers take on stderr.
#[derive(Debug, Default)]
pub(crate) struct ScratchLines {
    rows: usize,
}

impl ScratchLines {
    /// [`super::confirm`], remembering the rows it took.
    pub(crate) fn confirm(&mut self, question: &str, default: bool) -> io::Result<bool> {
        let answer = prompt_line(question)?;
        let columns = crossterm::terminal::size()
            .ok()
            .map(|(columns, _)| columns)
            .filter(|&columns| columns > 0)
            .unwrap_or(FALLBACK_COLUMNS);
        self.rows += rows(&format!("{question}{answer}"), columns);
        Ok(is_yes(&answer, default))
    }

    /// Erases the rows above the cursor that the questions took, when they went to a
    /// terminal. Those questions read their answers from a terminal too, which echoed the
    /// Return that ended each one, so the cursor is at the start of the row below them.
    pub(crate) fn clear(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        if rows == 0 || !io::stderr().is_terminal() || !io::stdin().is_terminal() {
            return;
        }
        // On Windows, crossterm turns the console's escape sequences on before the first one, or
        // moves the cursor through the console's own calls where it cannot: a classic console
        // would otherwise print the sequences as text.
        let mut stderr = io::stderr();
        let _ = erase(&mut stderr, rows).and_then(|()| stderr.flush());
    }
}

/// How many rows `text` fills in a terminal `columns` wide, counting the row it ends on.
fn rows(text: &str, columns: u16) -> usize {
    text.width().div_ceil(usize::from(columns)).max(1)
}

/// To the first column `rows` rows up, then everything from there to the end of the screen.
fn erase(out: &mut impl Write, rows: usize) -> io::Result<()> {
    let up = u16::try_from(rows).unwrap_or(u16::MAX);
    queue!(
        out,
        MoveToColumn(0),
        MoveUp(up),
        Clear(ClearType::FromCursorDown)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_count_wide_characters_and_wrapping() {
        assert_eq!(rows("", 80), 1);
        assert_eq!(rows("Share ~/x with claude1? [Y/n] y", 80), 1);
        assert_eq!(
            rows(&"a".repeat(80), 80),
            1,
            "the last column does not wrap yet"
        );
        assert_eq!(rows(&"a".repeat(81), 80), 2);
        assert_eq!(
            rows(&"共".repeat(41), 80),
            2,
            "wide characters take two columns"
        );
    }

    #[test]
    fn erasing_goes_up_and_clears_below() {
        let mut written = Vec::new();
        erase(&mut written, 2).unwrap();
        assert_eq!(written, b"\x1b[1G\x1b[2A\x1b[J");
    }

    #[test]
    fn erasing_more_rows_than_a_terminal_has_goes_to_the_top() {
        let mut written = Vec::new();
        erase(&mut written, usize::MAX).unwrap();
        assert_eq!(written, b"\x1b[1G\x1b[65535A\x1b[J");
    }
}
