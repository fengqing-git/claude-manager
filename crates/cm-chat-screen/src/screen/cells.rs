//! The screen cell by cell, for a client that draws it itself: each row as runs of cells drawn
//! alike, and the cursor. A row reads as a terminal fed [`crate::Screen::snapshot`] reads it, so
//! what `snapshot.rs` cannot redraw is left out here too.

/// A color as the program set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellColor {
    /// The terminal's own foreground or background.
    #[default]
    Default,
    /// One of the 256 indexed colors; 0 to 7 are the basic ones and 8 to 15 their bright ones.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl CellColor {
    fn of(color: vt100::Color) -> Self {
        match color {
            vt100::Color::Default => Self::Default,
            vt100::Color::Idx(index) => Self::Indexed(index),
            vt100::Color::Rgb(red, green, blue) => Self::Rgb(red, green, blue),
        }
    }
}

/// How a cell is drawn. The default is the terminal's own colors with nothing else on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellLook {
    pub fg: CellColor,
    pub bg: CellColor,
    pub is_bold: bool,
    pub is_dim: bool,
    pub is_italic: bool,
    pub is_underline: bool,
    pub is_inverse: bool,
}

impl CellLook {
    fn of_written(cell: &vt100::Cell) -> Self {
        Self {
            fg: CellColor::of(cell.fgcolor()),
            bg: CellColor::of(cell.bgcolor()),
            is_bold: cell.bold(),
            is_dim: cell.dim(),
            is_italic: cell.italic(),
            is_underline: cell.underline(),
            is_inverse: cell.inverse(),
        }
    }

    /// xterm paints an erased cell with the background the program had set and nothing else.
    fn of_erased(cell: &vt100::Cell) -> Self {
        Self {
            bg: CellColor::of(cell.bgcolor()),
            ..Self::default()
        }
    }
}

/// Cells side by side in a row, drawn alike.
///
/// Either every cell of a run is one column wide, or every cell is two (`is_wide`); the second
/// column of a wide character is never in `text`. Each cell holds exactly one Unicode scalar
/// value, an empty cell reading as a space, so `text.chars().count()` times the width of a cell
/// is `cells`. The one exception: a cell holding more than one (a letter with combining marks, an
/// emoji with VS16, a ZWJ sequence) is a run of its own, `cells` 1 or 2, and its whole `text` is
/// drawn in that one cell. A run whose `text` has more `char`s than it has cells is such a cell.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CellRun {
    /// The first column.
    pub col: u16,
    /// How many columns the run covers.
    pub cells: u16,
    pub text: String,
    pub look: CellLook,
    pub is_wide: bool,
}

/// A row as runs of cells drawn alike.
///
/// The runs follow each other without gaps from column 0, in column order. The row ends at its
/// last cell that holds a character or that is erased to a background other than the default:
/// the erased cells after it are left out, and an empty cell before it reads as a space. An
/// erased cell's look is only its background, as xterm paints it, whatever else was set when the
/// program erased it. A wide character cut off at the end of the row is left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ScreenRow {
    pub runs: Vec<CellRun>,
    /// The row's text goes on in the next row: the program's text wrapped at the end of this one,
    /// whose last column still holds it.
    pub is_wrapped: bool,
}

/// Where the cursor is on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor {
    /// From the top of the screen, the scrollback not counted: add
    /// [`crate::Screen::scrollback_len`] for the index [`crate::Screen::rows`] takes.
    pub row: u16,
    /// The last column while the cursor waits to wrap after it.
    pub col: u16,
    pub is_visible: bool,
}

pub(crate) fn cursor(screen: &vt100::Screen) -> Cursor {
    let (_, cols) = screen.size();
    let (row, col) = screen.cursor_position();
    Cursor {
        row,
        col: col.min(cols.get() - 1),
        is_visible: !screen.hide_cursor(),
    }
}

/// One cell's share of a row: where it starts, what it shows and how wide it is.
struct Drawn<'a> {
    col: u16,
    text: &'a str,
    look: CellLook,
    is_wide: bool,
}

/// Row `row` in view, read as `Writer::row` in `snapshot.rs` redraws it: cells past the
/// screen's width, a right half with no left half, and a wide character with no room for its
/// right half are not drawn there.
pub(crate) fn row(screen: &vt100::Screen, row: u16) -> ScreenRow {
    let (_, cols) = screen.size();
    let cols = cols.get();
    let mut drawn = Vec::new();
    // How many of `drawn` the row keeps, and the column after its last written cell.
    let (mut kept, mut written_end) = (0, 0);
    let mut col = 0;
    while col < cols {
        let Some(cell) = screen.cell(row, col) else {
            break;
        };
        if cell.is_wide_continuation() {
            drawn.push(blank(col, CellLook::default()));
            col += 1;
        } else if cell.has_contents() {
            let is_wide = cell.is_wide();
            let width = if is_wide { 2 } else { 1 };
            if col + width > cols {
                break;
            }
            drawn.push(Drawn {
                col,
                text: cell.contents(),
                look: CellLook::of_written(cell),
                is_wide,
            });
            col += width;
            kept = drawn.len();
            written_end = col;
        } else {
            let look = CellLook::of_erased(cell);
            drawn.push(blank(col, look));
            col += 1;
            if look != CellLook::default() {
                kept = drawn.len();
            }
        }
    }
    drawn.truncate(kept);
    ScreenRow {
        runs: runs(drawn),
        is_wrapped: screen.row_wrapped(row) && written_end == cols,
    }
}

fn blank(col: u16, look: CellLook) -> Drawn<'static> {
    Drawn {
        col,
        text: " ",
        look,
        is_wide: false,
    }
}

fn runs(drawn: Vec<Drawn<'_>>) -> Vec<CellRun> {
    let mut runs: Vec<CellRun> = Vec::new();
    let mut is_last_open = false;
    for cell in drawn {
        let width = if cell.is_wide { 2 } else { 1 };
        let is_single = cell.text.chars().nth(1).is_none();
        match runs.last_mut() {
            Some(run)
                if is_last_open
                    && is_single
                    && run.look == cell.look
                    && run.is_wide == cell.is_wide =>
            {
                run.text.push_str(cell.text);
                run.cells += width;
            }
            _ => runs.push(CellRun {
                col: cell.col,
                cells: width,
                text: cell.text.to_owned(),
                look: cell.look,
                is_wide: cell.is_wide,
            }),
        }
        is_last_open = is_single;
    }
    runs
}

#[cfg(test)]
#[path = "cells_tests.rs"]
mod tests;
