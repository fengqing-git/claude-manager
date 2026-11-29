//! The screen's text as the app reads xterm's in `readTerminalTail`: each row of the current
//! screen as `translateToString(true)` gives it, then `features/terminal/screenTail.ts`.

use crate::js_text;

/// One row as xterm's `translateToString(true)` gives it: cells up to the last one holding a
/// character (a written space counts, an erased cell does not), an empty cell before that read
/// as a space, a wide character's second cell skipped.
pub(crate) fn row_text(screen: &vt100::Screen, row: u16) -> String {
    let (_, cols) = screen.size();
    let cols = cols.get();
    let cell_width = |cell: &vt100::Cell| if cell.is_wide() { 2 } else { 1 };
    let mut end = 0;
    for col in 0..cols {
        if let Some(cell) = screen.cell(row, col)
            && cell.has_contents()
        {
            end = col + cell_width(cell);
        }
    }
    let mut text = String::new();
    let mut col = 0;
    while col < end.min(cols) {
        match screen.cell(row, col) {
            Some(cell) if cell.has_contents() => {
                text.push_str(cell.contents());
                col += cell_width(cell);
            }
            _ => {
                text.push(' ');
                col += 1;
            }
        }
    }
    text
}

/// The rows `tail(screen, rows)` takes, last first: `screenTail(screen, rows)`. The CLI draws its
/// footer right under its content, which reaches the bottom of the screen only once the
/// conversation fills it; the blank rows below a short conversation are not its tail.
fn tail_rows(screen: &vt100::Screen, rows: usize) -> impl Iterator<Item = (u16, String)> + '_ {
    let (height, _) = screen.size();
    (0..height.get())
        .rev()
        .map(|row| (row, row_text(screen, row)))
        .skip_while(|(_, text)| js_text::trim(text).is_empty())
        .take(rows)
}

fn joined(mut last_first: Vec<String>) -> String {
    last_first.reverse();
    last_first.join("\n")
}

/// The last `rows` rows of the current screen, ending at its last row of text.
pub(crate) fn tail(screen: &vt100::Screen, rows: usize) -> String {
    joined(tail_rows(screen, rows).map(|(_, text)| text).collect())
}

/// Of `tail(screen, rows)`, the rows from its last one up, until one that reads otherwise on
/// `copy` in the same place: `(text, is_whole_tail)`, none when even the last row does.
pub(crate) fn fresh_tail(
    screen: &vt100::Screen,
    copy: &vt100::Screen,
    rows: usize,
) -> Option<(String, bool)> {
    let mut fresh = Vec::new();
    let mut is_whole_tail = true;
    for (row, text) in tail_rows(screen, rows) {
        if text != row_text(copy, row) {
            is_whole_tail = false;
            break;
        }
        fresh.push(text);
    }
    (is_whole_tail || !fresh.is_empty()).then(|| (joined(fresh), is_whole_tail))
}

/// `screenTail` over rows given as text, as the TypeScript tests give them.
#[cfg(test)]
fn screen_tail<S: AsRef<str>>(screen: &[S], rows: usize) -> String {
    let mut end = screen.len();
    while end > 0 && js_text::trim(screen[end - 1].as_ref()).is_empty() {
        end -= 1;
    }
    let tail: Vec<&str> = screen[end.saturating_sub(rows)..end]
        .iter()
        .map(AsRef::as_ref)
        .collect();
    tail.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_of(bytes: &[u8], cols: u16, rows: u16) -> Vec<String> {
        let mut parser = vt100::Parser::new(
            std::num::NonZeroU16::new(rows).unwrap(),
            std::num::NonZeroU16::new(cols).unwrap(),
            0,
        );
        parser.process(bytes);
        (0..rows)
            .map(|row| row_text(parser.screen(), row))
            .collect()
    }

    #[test]
    fn keeps_written_spaces_and_drops_erased_cells() {
        assert_eq!(
            rows_of(b"text   \r\nab\x1b[5Gc\r\n\x1b[44mblue\x1b[K", 20, 3),
            ["text   ", "ab  c", "blue"]
        );
    }

    #[test]
    fn reads_a_wide_character_once() {
        assert_eq!(rows_of("中文x".as_bytes(), 10, 1), ["中文x"]);
    }

    // screenTail.test.ts
    #[test]
    fn ends_at_the_last_row_of_text_not_at_the_bottom_of_the_screen() {
        let mut screen = vec!["banner", "", "box", "footer"];
        screen.extend(std::iter::repeat_n("", 30));
        assert_eq!(screen_tail(&screen, 2), "box\nfooter");
    }

    #[test]
    fn reads_the_bottom_rows_of_a_full_screen() {
        assert_eq!(screen_tail(&["a", "b", "c"], 2), "b\nc");
    }

    #[test]
    fn treats_rows_of_spaces_as_blank_and_keeps_blank_rows_inside_the_text() {
        assert_eq!(screen_tail(&["a", "", "b", "   ", ""], 3), "a\n\nb");
    }

    #[test]
    fn is_empty_for_an_empty_screen() {
        assert_eq!(screen_tail(&["", "  "], 6), "");
        assert_eq!(screen_tail::<&str>(&[], 6), "");
    }

    #[test]
    fn reads_no_rows_when_asked_for_none() {
        assert_eq!(screen_tail(&["a"], 0), "");
    }
}
