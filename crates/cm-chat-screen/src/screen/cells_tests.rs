use super::*;
use crate::Screen;

fn screen(cols: u16, rows: u16, bytes: &[u8]) -> Screen {
    let mut screen = Screen::new(cols, rows).unwrap();
    screen.feed(bytes);
    screen
}

/// The runs of the screen's top row.
fn first_row(cols: u16, bytes: &str) -> Vec<CellRun> {
    let screen = screen(cols, 3, bytes.as_bytes());
    screen.rows(screen.scrollback_len(), 1).remove(0).runs
}

fn run(col: u16, text: &str, look: CellLook) -> CellRun {
    let cells = u16::try_from(text.chars().count()).unwrap();
    CellRun {
        col,
        cells,
        text: text.to_owned(),
        look,
        is_wide: false,
    }
}

fn wide(col: u16, text: &str, cells: u16) -> CellRun {
    CellRun {
        col,
        cells,
        text: text.to_owned(),
        look: CellLook::default(),
        is_wide: true,
    }
}

fn plain(col: u16, text: &str) -> CellRun {
    run(col, text, CellLook::default())
}

#[test]
fn reads_each_attribute_into_the_look() {
    let on = CellLook::default();
    assert_eq!(
        first_row(
            20,
            "\x1b[1mB\x1b[22;2mD\x1b[22;3mI\x1b[23;4mU\x1b[24;7mV\x1b[mx"
        ),
        [
            run(
                0,
                "B",
                CellLook {
                    is_bold: true,
                    ..on
                }
            ),
            run(1, "D", CellLook { is_dim: true, ..on }),
            run(
                2,
                "I",
                CellLook {
                    is_italic: true,
                    ..on
                }
            ),
            run(
                3,
                "U",
                CellLook {
                    is_underline: true,
                    ..on
                }
            ),
            run(
                4,
                "V",
                CellLook {
                    is_inverse: true,
                    ..on
                }
            ),
            plain(5, "x"),
        ]
    );
}

#[test]
fn reads_basic_bright_256_and_truecolor_colors() {
    let colors = |fg, bg| CellLook {
        fg,
        bg,
        ..CellLook::default()
    };
    assert_eq!(
        first_row(
            20,
            "\x1b[31;42ma\x1b[91;102mb\x1b[38;5;200;48;5;17mc\x1b[38;2;1;2;3;48;2;4;5;6md\x1b[39;49me"
        ),
        [
            run(0, "a", colors(CellColor::Indexed(1), CellColor::Indexed(2))),
            run(
                1,
                "b",
                colors(CellColor::Indexed(9), CellColor::Indexed(10))
            ),
            run(
                2,
                "c",
                colors(CellColor::Indexed(200), CellColor::Indexed(17))
            ),
            run(
                3,
                "d",
                colors(CellColor::Rgb(1, 2, 3), CellColor::Rgb(4, 5, 6))
            ),
            plain(4, "e"),
        ]
    );
}

#[test]
fn joins_cells_drawn_alike_into_one_run() {
    let bold = CellLook {
        is_bold: true,
        ..CellLook::default()
    };
    assert_eq!(
        first_row(20, "ab\x1b[1mcd\x1b[mef"),
        [plain(0, "ab"), run(2, "cd", bold), plain(4, "ef")]
    );
}

#[test]
fn reads_wide_characters_as_runs_of_two_column_cells() {
    assert_eq!(
        first_row(20, "a中文b"),
        [plain(0, "a"), wide(1, "中文", 4), plain(5, "b")]
    );
}

#[test]
fn gives_a_cell_with_combining_marks_a_run_of_its_own() {
    assert_eq!(
        first_row(20, "xe\u{301}e\u{301}y"),
        [
            plain(0, "x"),
            CellRun {
                cells: 1,
                ..plain(1, "e\u{301}")
            },
            CellRun {
                cells: 1,
                ..plain(2, "e\u{301}")
            },
            plain(3, "y"),
        ]
    );
}

#[test]
fn gives_an_emoji_with_vs16_a_wide_run_of_its_own() {
    assert_eq!(
        first_row(20, "❤\u{fe0f}❤\u{fe0f}x"),
        [
            wide(0, "❤\u{fe0f}", 2),
            wide(2, "❤\u{fe0f}", 2),
            plain(4, "x")
        ]
    );
}

#[test]
fn keeps_an_erased_tail_painted_with_a_background_as_xterm_paints_it() {
    let blue = CellLook {
        bg: CellColor::Indexed(4),
        ..CellLook::default()
    };
    assert_eq!(
        first_row(8, "ab\x1b[1;31;44m\x1b[K\x1b[m"),
        [plain(0, "ab"), run(2, "      ", blue)]
    );
    assert_eq!(
        first_row(8, "a\x1b[44m\x1b[2X\x1b[m\x1b[4Cb"),
        [plain(0, "a"), run(1, "  ", blue), plain(3, "  b")]
    );
}

#[test]
fn leaves_out_erased_cells_with_no_background_after_the_last_character() {
    assert_eq!(first_row(8, "ab\x1b[31;4;7m\x1b[K\x1b[m"), [plain(0, "ab")]);
    assert_eq!(first_row(8, "ab  "), [plain(0, "ab  ")]);
    assert_eq!(first_row(8, "ab\x1b[5Gc"), [plain(0, "ab  c")]);
    assert_eq!(first_row(8, ""), []);
}

#[test]
fn reads_a_right_half_left_alone_as_an_empty_cell() {
    assert_eq!(
        first_row(8, "中文\x1b[1Ga"),
        [plain(0, "a "), wide(2, "文", 2)]
    );
}

#[test]
fn says_which_rows_wrapped_into_the_next() {
    let screen = screen(5, 3, b"abcdefg\r\nhi");
    let rows = screen.rows(0, 3);
    assert_eq!(rows[0].runs, [plain(0, "abcde")]);
    assert!(rows[0].is_wrapped);
    assert_eq!(rows[1].runs, [plain(0, "fg")]);
    assert!(!rows[1].is_wrapped);
    assert!(!rows[2].is_wrapped);
    let screen = self::screen(6, 2, "ab中文".as_bytes());
    assert!(!screen.rows(0, 1)[0].is_wrapped);
    let screen = self::screen(6, 2, "ab中文x".as_bytes());
    assert!(screen.rows(0, 1)[0].is_wrapped);
}

#[test]
fn puts_a_cursor_waiting_to_wrap_on_the_last_column() {
    let screen = screen(5, 3, b"ab\r\nabcde");
    assert_eq!(
        screen.cursor(),
        Cursor {
            row: 1,
            col: 4,
            is_visible: true
        }
    );
    let screen = self::screen(5, 3, b"\x1b[3;2H\x1b[?25l");
    assert_eq!(
        screen.cursor(),
        Cursor {
            row: 2,
            col: 1,
            is_visible: false
        }
    );
}
