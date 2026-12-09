//! Reading `Screen::rows` in tests: a row's text, and what its runs promise.

use cm_chat_screen::{CellRun, ScreenRow};

/// The row's text: each run's in turn, a space for each empty cell before the row's end.
pub fn text(row: &ScreenRow) -> String {
    row.runs.iter().map(|run| run.text.as_str()).collect()
}

fn width(run: &CellRun) -> usize {
    if run.is_wide { 2 } else { 1 }
}

/// Whether each of the run's cells holds one `char`, rather than the run being one cell of many.
fn is_one_char_a_cell(run: &CellRun) -> bool {
    run.text.chars().count() * width(run) == usize::from(run.cells)
}

/// Checks what `ScreenRow` and `CellRun` promise of a row of a screen `cols` wide: runs from
/// column 0 without gaps, one `char` a cell or one cell of many, the screen's width, and runs as
/// long as they can be.
pub fn assert_runs_keep_their_promises(row: &ScreenRow, cols: u16, at: &str) {
    let mut col = 0;
    let mut previous: Option<&CellRun> = None;
    for run in &row.runs {
        assert_eq!(run.col, col, "{at}: runs follow each other: {row:?}");
        assert!(run.cells > 0, "{at}: an empty run: {row:?}");
        if !is_one_char_a_cell(run) {
            assert!(
                usize::from(run.cells) == width(run) && run.text.chars().count() > 1,
                "{at}: a run that is neither one char a cell nor one cell: {run:?}"
            );
        }
        if let Some(previous) = previous {
            let is_one_run = is_one_char_a_cell(previous)
                && is_one_char_a_cell(run)
                && previous.look == run.look
                && previous.is_wide == run.is_wide;
            assert!(!is_one_run, "{at}: two runs drawn alike: {row:?}");
        }
        col += run.cells;
        previous = Some(run);
    }
    assert!(col <= cols, "{at}: wider than the screen: {row:?}");
    if row.is_wrapped {
        assert_eq!(col, cols, "{at}: wrapped short of the last column: {row:?}");
    }
}
