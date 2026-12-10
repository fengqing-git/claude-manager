use std::num::NonZeroU16;

use super::*;

#[derive(Debug, PartialEq, Eq)]
struct Row {
    cells: Vec<vt100::Cell>,
    /// Wrapped into the next row after a written last cell, the wrapping a snapshot redraws.
    goes_on: bool,
}

/// Everything a snapshot promises to redraw, read straight from vt100.
#[derive(Debug, PartialEq, Eq)]
struct State {
    scrollback: Vec<Row>,
    rows: Vec<Row>,
    cursor: (u16, u16),
    attrs: Attrs,
    saved: ((u16, u16), Attrs),
    modes: Modes,
    /// The main screen once `ESC [?1049l` leaves the alternate one.
    after_leaving: Option<Box<State>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Modes {
    is_alternate: bool,
    is_cursor_hidden: bool,
    is_bracketed_paste: bool,
    is_application_cursor: bool,
    is_application_keypad: bool,
    mouse: vt100::MouseProtocolMode,
    encoding: vt100::MouseProtocolEncoding,
    cursor_style: vt100::CursorStyle,
}

fn parser(cols: u16, rows: u16, scrollback: usize) -> vt100::Parser {
    vt100::Parser::new(
        NonZeroU16::new(rows).unwrap(),
        NonZeroU16::new(cols).unwrap(),
        scrollback,
    )
}

fn copy_of(screen: &vt100::Screen) -> vt100::Parser {
    let (rows, cols) = screen.size();
    let mut copy = parser(cols.get(), rows.get(), 0);
    *copy.screen_mut() = screen.clone();
    copy
}

fn view(screen: &vt100::Screen, rows: u16) -> Vec<Row> {
    let (_, cols) = screen.size();
    let cols = cols.get();
    (0..rows)
        .map(|row| {
            let cells: Vec<vt100::Cell> = (0..cols)
                .map(|col| screen.cell(row, col).unwrap().clone())
                .collect();
            let last = &cells[usize::from(cols - 1)];
            let is_last_written = last.has_contents()
                || (last.is_wide_continuation() && cells[usize::from(cols - 2)].has_contents());
            Row {
                goes_on: screen.row_wrapped(row) && is_last_written,
                cells,
            }
        })
        .collect()
}

fn state(screen: &vt100::Screen) -> State {
    let (height, _) = screen.size();
    let mut copy = copy_of(screen);
    let mut scrollback = Vec::new();
    let mut back = copy.screen().scrollback_len();
    while back > 0 {
        copy.screen_mut().set_scrollback(back);
        let page = back.min(usize::from(height.get()));
        scrollback.extend(view(copy.screen(), u16::try_from(page).unwrap()));
        back -= page;
    }
    copy.screen_mut().set_scrollback(0);
    copy.process(b"\x1b8");
    let after_leaving = screen.alternate_screen().then(|| {
        let mut left = copy_of(screen);
        left.process(b"\x1b[?1049l");
        Box::new(state(left.screen()))
    });
    State {
        scrollback,
        rows: view(screen, height.get()),
        cursor: screen.cursor_position(),
        attrs: Attrs::of_screen(screen),
        saved: (
            copy.screen().cursor_position(),
            Attrs::of_screen(copy.screen()),
        ),
        modes: Modes {
            is_alternate: screen.alternate_screen(),
            is_cursor_hidden: screen.hide_cursor(),
            is_bracketed_paste: screen.bracketed_paste(),
            is_application_cursor: screen.application_cursor(),
            is_application_keypad: screen.application_keypad(),
            mouse: screen.mouse_protocol_mode(),
            encoding: screen.mouse_protocol_encoding(),
            cursor_style: screen.cursor_style(),
        },
        after_leaving,
    }
}

/// A fresh terminal of the same size, given the snapshot of `original`. The scrollback is
/// passed in: in the alternate screen vt100 reports the alternate one's, which has none.
fn redrawn(original: &vt100::Parser, scrollback: usize) -> vt100::Parser {
    let screen = original.screen();
    let (rows, cols) = screen.size();
    let mut fresh = parser(cols.get(), rows.get(), scrollback);
    fresh.process(b"\x1b[31mleft over\r\n\x1b[?2004h");
    fresh.process(snapshot(screen).as_bytes());
    fresh
}

/// The snapshot redraws `bytes`' screen, and both read `then` the same way afterwards.
fn assert_redrawn(cols: u16, rows: u16, scrollback: usize, bytes: &[u8], then: &[u8]) {
    let mut original = parser(cols, rows, scrollback);
    original.process(bytes);
    let mut fresh = redrawn(&original, scrollback);
    assert_eq!(state(fresh.screen()), state(original.screen()));
    original.process(then);
    fresh.process(then);
    assert_eq!(
        state(fresh.screen()),
        state(original.screen()),
        "after {then:?}"
    );
}

#[test]
fn redraws_text_with_its_attributes_wide_characters_and_erased_cells() {
    let bytes = [
        "\x1b[1mbold\x1b[22m \x1b[2mdim\x1b[0m \x1b[3;4;7mmixed\x1b[m\r\n",
        "\x1b[31mred\x1b[92mbright\x1b[38;5;100m256\x1b[38;2;1;2;3mrgb\x1b[39m\r\n",
        "\x1b[44mblue to the end\x1b[K\x1b[m\r\n",
        "中文 😀 e\u{301} ❤\u{fe0f} x\x1b[41m\x1b[3X\x1b[m\x1b[8Cy   \r\n",
        "\x1b[5;3Hplaced\x1b[45m \x1b[m",
    ]
    .concat();
    assert_redrawn(24, 6, 100, bytes.as_bytes(), "more text".as_bytes());
}

#[test]
fn keeps_the_scrollback_and_lines_that_wrapped_into_the_next_row() {
    let mut bytes = String::new();
    for line in 0..30 {
        if line % 4 == 0 {
            bytes.push_str(&format!("{line:02} a line long enough to wrap twice\r\n"));
        } else {
            bytes.push_str(&format!("\x1b[3{}m{line:02}\x1b[m\r\n", line % 8));
        }
    }
    bytes.push_str("一二三四五六七八九十");
    for scrollback in [1000, 7, 0] {
        assert_redrawn(10, 4, scrollback, bytes.as_bytes(), b"\r\nnext");
    }
}

#[test]
fn leaves_the_cursor_waiting_to_wrap_where_it_did() {
    assert_redrawn(5, 3, 10, b"1\r\n2\r\nabcde", b"X");
    assert_redrawn(6, 3, 10, "ab中文".as_bytes(), b"X");
    assert_redrawn(5, 3, 10, b"abcde\r\nfghij", b"\x1b[1;1HX");
}

#[test]
fn keeps_the_saved_cursor_and_the_drawing_attributes() {
    assert_redrawn(
        20,
        5,
        10,
        b"text\x1b[3;4H\x1b[31m\x1b7\x1b[1;1H\x1b[1;32m",
        b"now\x1b8red",
    );
}

#[test]
fn keeps_the_alternate_screen_and_what_leaving_it_brings_back() {
    let mut bytes = Vec::new();
    for line in 0..12 {
        bytes.extend_from_slice(format!("main {line}\r\n").as_bytes());
    }
    bytes.extend_from_slice(b"\x1b[33mprompt> \x1b[?1049h\x1b[2;3H\x1b[7mfull screen\x1b[27m");
    bytes.extend_from_slice(b"\x1b[5;1Hbottom");
    assert_redrawn(20, 5, 100, &bytes, b"\x1b[?1049lback");
    assert_redrawn(20, 5, 100, &bytes, b"\x1b[?47lback");
}

#[test]
fn keeps_the_modes_that_change_what_input_sends() {
    assert_redrawn(
        20,
        4,
        10,
        b"\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1h\x1b=\x1b[?25l\x1b[4 qtext",
        b"\x1b[?1002l",
    );
    assert_redrawn(20, 4, 10, b"\x1b[?1000h\x1b[?1005h", b"");
}

#[test]
fn reads_on_the_same_after_a_resize() {
    let mut bytes = Vec::new();
    for line in 0..20 {
        bytes.extend_from_slice(format!("line {line} of the history\r\n").as_bytes());
    }
    bytes.extend_from_slice(b"\x1b[32m> ");
    let mut original = parser(30, 6, 1000);
    original.process(&bytes);
    let mut fresh = redrawn(&original, 1000);
    for (rows, cols) in [(10, 30), (4, 20), (12, 40)] {
        let (rows, cols) = (
            NonZeroU16::new(rows).unwrap(),
            NonZeroU16::new(cols).unwrap(),
        );
        original.set_size(rows, cols);
        fresh.set_size(rows, cols);
        assert_eq!(state(fresh.screen()), state(original.screen()));
    }
}

#[test]
fn starts_with_a_reset_and_draws_a_blank_screen_as_one() {
    let original = parser(10, 3, 10);
    let snapshot = snapshot(original.screen());
    assert!(snapshot.starts_with("\x1bc"), "{snapshot:?}");
    assert!(snapshot.len() < 40, "{snapshot:?}");
    assert_eq!(
        state(redrawn(&original, 10).screen()),
        state(original.screen())
    );
}

#[test]
fn keeps_as_many_of_the_newest_scrollback_rows_as_fit() {
    let mut bytes = String::new();
    for line in 0..60 {
        bytes.push_str(&match line % 5 {
            0 => format!("{line:02} a line long enough to wrap\r\n"),
            1 => format!("\x1b[3{}m{line:02}\x1b[m\r\n", line % 8),
            2 => String::from("\r\n"),
            3 => format!("\x1b[44m{line:02}\x1b[K\x1b[m 中文\r\n"),
            _ => format!("{line:02} 一二三四五六七\r\n"),
        });
    }
    for is_alternate in [false, true] {
        let mut original = parser(12, 4, 1000);
        original.process(bytes.as_bytes());
        if is_alternate {
            original.process(b"\x1b[?1049h\x1b[2;2Hfull screen");
        }
        let screen = original.screen();
        let all = drawn(screen, 0).scrollback_len;
        assert!(all > 40, "{all}");
        let sizes: Vec<usize> = (0..=all)
            .map(|keep| drawn(screen, keep).text.len())
            .collect();
        // What the halving relies on.
        assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]), "{sizes:?}");
        assert_eq!(drawn(screen, all).text, snapshot(screen));
        let edges = sizes.iter().flat_map(|&size| [size - 1, size, size + 1]);
        for max in edges.chain([0]) {
            let keep = sizes.iter().rposition(|&size| size <= max).unwrap_or(0);
            assert_eq!(
                snapshot_within(screen, max),
                drawn(screen, keep).text,
                "within {max}"
            );
        }
    }
}
