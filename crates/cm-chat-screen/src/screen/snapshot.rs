//! Bytes that draw a screen into a fresh terminal of the same size as it stands: the scrollback,
//! every cell with its attributes and wrapping, the cursor and the one ESC 7 saved, the drawing
//! attributes, and the modes a program sets for its input (alternate screen, bracketed paste,
//! mouse reporting and its encoding, keypad and cursor keys, cursor style and visibility).
//!
//! What vt100 does not let a reader see is left out: the scroll region and origin mode, a cursor
//! the alternate screen saved for itself, a cursor waiting to wrap after an erased last cell,
//! and whatever vt100 does not keep at all (titles, hyperlinks, character sets, focus or
//! keyboard reporting modes). A row can only be made to wrap by filling it, so a scrollback row
//! that wrapped before the screen grew wider comes out as a line of its own; it looks the same,
//! and stays so if the screen narrows again, where vt100 would still count it as wrapped.
//!
//! vt100 has no reader for the whole scrollback: [`vt100::Screen::set_scrollback`] scrolls the
//! view back and `cell` reads the rows in view, so the rows are read a page at a time, oldest
//! first, on a copy of the screen. A snapshot cut down to a size starts that many rows back.

use std::fmt::Write as _;

/// The drawing attributes of a cell or of the text to come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Attrs {
    fg: vt100::Color,
    bg: vt100::Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Attrs {
    fn of_cell(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    fn of_screen(screen: &vt100::Screen) -> Self {
        Self {
            fg: screen.fgcolor(),
            bg: screen.bgcolor(),
            bold: screen.bold(),
            dim: screen.dim(),
            italic: screen.italic(),
            underline: screen.underline(),
            inverse: screen.inverse(),
        }
    }
}

pub(crate) fn snapshot(screen: &vt100::Screen) -> String {
    drawn(screen, usize::MAX).text
}

/// The snapshot with as many of the newest scrollback rows as fit in `max` bytes, or none.
pub(crate) fn snapshot_within(screen: &vt100::Screen, max: usize) -> String {
    let whole = drawn(screen, usize::MAX);
    if whole.text.len() <= max {
        return whole.text;
    }
    let mut fitting = drawn(screen, 0).text;
    if fitting.len() > max {
        return fitting;
    }
    // An older row only adds to what is drawn, so the rows that fit are found by halving.
    let (mut low, mut high) = (1, whole.scrollback_len);
    while low < high {
        let middle = low + (high - low) / 2;
        let text = drawn(screen, middle).text;
        if text.len() <= max {
            fitting = text;
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    fitting
}

struct Drawn {
    text: String,
    /// The rows of scrollback there were to draw.
    scrollback_len: usize,
}

/// The snapshot with only the newest `keep` rows of the scrollback.
fn drawn(screen: &vt100::Screen, keep: usize) -> Drawn {
    let (height, width) = screen.size();
    let mut copy = vt100::Parser::new(height, width, 0);
    *copy.screen_mut() = screen.clone();
    let cursor = screen.cursor_position();
    let attrs = Attrs::of_screen(screen);
    let mut writer = Writer {
        out: String::from("\x1bc"),
        attrs: Attrs::default(),
        cols: width.get(),
    };
    let is_alternate = screen.alternate_screen();
    if is_alternate {
        // Leaves the alternate screen without the restore of 1049, keeping its rows and cursor.
        copy.process(b"\x1b[?47l");
    }
    let scrollback_len = copy.screen().scrollback_len();
    writer.grid(copy.screen_mut(), keep);
    copy.process(b"\x1b8");
    let (row, col) = copy.screen().cursor_position();
    writer.move_to(row, col.min(writer.cols - 1));
    writer.set_attrs(Attrs::of_screen(copy.screen()));
    writer.out.push_str("\x1b7");
    if is_alternate {
        copy.process(b"\x1b[?47h");
        writer.out.push_str("\x1b[?47h\x1b[H");
        writer.rows(copy.screen(), 0..height.get(), Previous::Nothing);
    }
    writer.place_cursor(copy.screen(), cursor);
    writer.set_attrs(attrs);
    if screen.hide_cursor() {
        writer.out.push_str("\x1b[?25l");
    }
    writer.out.push_str(&screen.input_mode_formatted());
    Drawn {
        text: writer.out,
        scrollback_len,
    }
}

/// How the row written last ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Previous {
    Nothing,
    Ended,
    /// It wrapped into the next row, and the cursor waits to wrap after it.
    GoesOn,
}

struct Writer {
    out: String,
    /// The attributes the receiving terminal draws with now.
    attrs: Attrs,
    cols: u16,
}

impl Writer {
    /// The newest `keep` rows of the scrollback, oldest first, then the screen: the rows that do
    /// not fit scroll into the receiving terminal's scrollback as they did on the screen.
    fn grid(&mut self, screen: &mut vt100::Screen, keep: usize) {
        let (height, _) = screen.size();
        let mut previous = Previous::Nothing;
        let mut back = screen.scrollback_len().min(keep);
        while back > 0 {
            screen.set_scrollback(back);
            let page = u16::try_from(back.min(usize::from(height.get()))).unwrap_or(height.get());
            previous = self.rows(screen, 0..page, previous);
            back -= usize::from(page);
        }
        screen.set_scrollback(0);
        self.rows(screen, 0..height.get(), previous);
    }

    /// Rows in view, each on the line after the one before.
    fn rows(
        &mut self,
        screen: &vt100::Screen,
        rows: std::ops::Range<u16>,
        mut previous: Previous,
    ) -> Previous {
        for row in rows {
            if previous == Previous::Ended {
                // The default background, which xterm gives the line it scrolls in.
                self.set_attrs(Attrs::default());
                self.out.push_str("\r\n");
            }
            previous = if self.row(screen, row, previous == Previous::GoesOn) {
                Previous::GoesOn
            } else {
                Previous::Ended
            };
        }
        previous
    }

    /// One row, with the cursor at its start or, when `is_continued`, waiting to wrap at the
    /// end of the row before. Says whether the row goes on into the next one: it wrapped on the
    /// screen and the cursor now waits to wrap after its last cell.
    fn row(&mut self, screen: &vt100::Screen, row: u16, is_continued: bool) -> bool {
        let cell = |col: u16| screen.cell(row, col);
        if is_continued && !cell(0).is_some_and(vt100::Cell::has_contents) {
            // A space wraps the cursor as the program's text did, and is erased again.
            self.set_attrs(Attrs::default());
            self.out.push_str(" \x08\x1b[X");
        }
        let mut cursor = 0;
        let mut col = 0;
        while col < self.cols {
            let Some(current) = cell(col) else {
                break;
            };
            let attrs = Attrs::of_cell(current);
            if current.is_wide_continuation() {
                col += 1;
            } else if current.has_contents() {
                let width = if current.is_wide() { 2 } else { 1 };
                if col + width > self.cols {
                    break;
                }
                self.move_right(&mut cursor, col);
                self.set_attrs(attrs);
                self.out.push_str(current.contents());
                col += width;
                cursor = col;
            } else if attrs != Attrs::default() {
                let start = col;
                while cell(col).is_some_and(|erased| {
                    !erased.has_contents()
                        && !erased.is_wide_continuation()
                        && Attrs::of_cell(erased) == attrs
                }) {
                    col += 1;
                }
                self.move_right(&mut cursor, start);
                self.set_attrs(attrs);
                if col >= self.cols {
                    self.out.push_str("\x1b[K");
                } else {
                    self.push(format_args!("\x1b[{}X", col - start));
                }
            } else {
                col += 1;
            }
        }
        screen.row_wrapped(row) && cursor == self.cols
    }

    /// Puts the cursor where `screen` has it, also when it waits to wrap after the last cell:
    /// writing that cell again leaves it there.
    fn place_cursor(&mut self, screen: &vt100::Screen, (row, col): (u16, u16)) {
        if col < self.cols {
            self.move_to(row, col);
            return;
        }
        let mut last = self.cols - 1;
        if screen
            .cell(row, last)
            .is_some_and(vt100::Cell::is_wide_continuation)
        {
            last = last.saturating_sub(1);
        }
        match screen.cell(row, last).filter(|cell| cell.has_contents()) {
            Some(cell) => {
                self.move_to(row, last);
                self.set_attrs(Attrs::of_cell(cell));
                self.out.push_str(cell.contents());
            }
            None => self.move_to(row, self.cols - 1),
        }
    }

    fn move_to(&mut self, row: u16, col: u16) {
        self.push(format_args!(
            "\x1b[{};{}H",
            u32::from(row) + 1,
            u32::from(col) + 1
        ));
    }

    fn move_right(&mut self, cursor: &mut u16, col: u16) {
        if col > *cursor {
            self.push(format_args!("\x1b[{}C", col - *cursor));
            *cursor = col;
        }
    }

    fn set_attrs(&mut self, attrs: Attrs) {
        if attrs == self.attrs {
            return;
        }
        self.out.push_str("\x1b[0");
        for (is_on, code) in [
            (attrs.bold, "1"),
            (attrs.dim, "2"),
            (attrs.italic, "3"),
            (attrs.underline, "4"),
            (attrs.inverse, "7"),
        ] {
            if is_on {
                self.out.push(';');
                self.out.push_str(code);
            }
        }
        self.color(attrs.fg, 30);
        self.color(attrs.bg, 40);
        self.out.push('m');
        self.attrs = attrs;
    }

    /// `base` is 30 for the foreground and 40 for the background. The 16 basic colors go as
    /// programs usually send them, which is how xterm tells them from the same 256-color index.
    fn color(&mut self, color: vt100::Color, base: u8) {
        match color {
            vt100::Color::Default => {}
            vt100::Color::Idx(index @ 0..=7) => self.push(format_args!(";{}", base + index)),
            vt100::Color::Idx(index @ 8..=15) => {
                self.push(format_args!(";{}", base + 60 + index - 8));
            }
            vt100::Color::Idx(index) => self.push(format_args!(";{};5;{index}", base + 8)),
            vt100::Color::Rgb(red, green, blue) => {
                self.push(format_args!(";{};2;{red};{green};{blue}", base + 8));
            }
        }
    }

    fn push(&mut self, arguments: std::fmt::Arguments<'_>) {
        // Writing to a String cannot fail.
        let _ = self.out.write_fmt(arguments);
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
