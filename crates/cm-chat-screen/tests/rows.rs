//! `Screen::rows` and `Screen::cursor`, the screen as a client that draws it reads it: the text
//! is xterm's wherever the tails agree, the runs keep their promises on every tape, and the
//! scrollback reads on into the screen.

mod common;

use cm_chat_screen::Screen;
use common::rows::{assert_runs_keep_their_promises, text};
use common::{ALL, PROBES_READ_OTHERWISE, Tape, whole};

/// Trailing spaces left out on both sides: xterm's rows end at the last written cell, while
/// `rows` also keeps erased cells painted with a background.
fn trimmed(text: &str) -> &str {
    text.trim_end_matches(' ')
}

#[test]
fn every_screen_row_reads_as_xterm_reads_it_where_the_tails_agree() {
    let mut compared = 0;
    for (name, differing) in [
        ("session-80x24", &[][..]),
        ("transcribed-80x24", &[][..]),
        ("probes-80x24", &PROBES_READ_OTHERWISE[..]),
    ] {
        let tape = Tape::read(name);
        let oracle = tape.oracle();
        tape.play(whole, |index, label, _, screen| {
            if differing.contains(&label) {
                return;
            }
            let rows = screen.rows(screen.scrollback_len(), ALL);
            assert_eq!(rows.len(), oracle[index].len(), "{name} {label}");
            for (at, (row, xterm)) in rows.iter().zip(&oracle[index]).enumerate() {
                assert_eq!(
                    trimmed(&text(row)),
                    trimmed(xterm),
                    "{name} {label}, row {at}: {row:?}"
                );
            }
            compared += 1;
        });
    }
    assert_eq!(compared, 182 + 75 + 45 - PROBES_READ_OTHERWISE.len());
}

const TAPES: [&str; 11] = [
    "session-80x24",
    "transcribed-80x24",
    "probes-80x24",
    "ink-redraw-80x24",
    "cli-fullscreen-120x40-100x36",
    "cli-inline-120x40-100x36",
    "redraw-120x40-80x24",
    "resize-120x40-80x24",
    "resize-200x50-200x30-120x50-200x50",
    "resize-80x24-120x40-80x24-60x20",
    "resize-history-120x30-60x30",
];

/// Every row, scrollback included, at every checkpoint of every tape; the screen's rows read as
/// `tail` reads them.
#[test]
fn every_row_of_every_tape_keeps_the_promises_of_its_runs() {
    let mut rows_read = 0;
    for name in TAPES {
        let tape = Tape::read(name);
        tape.play(whole, |_, label, _, screen| {
            let (cols, height) = screen.size();
            let rows = screen.rows(0, ALL);
            assert_eq!(
                rows.len(),
                screen.scrollback_len() + usize::from(height),
                "{name} {label}"
            );
            for (index, row) in rows.iter().enumerate() {
                assert_runs_keep_their_promises(row, cols, &format!("{name} {label}, row {index}"));
            }
            let mut texts: Vec<String> = rows[screen.scrollback_len()..]
                .iter()
                .map(|row| trimmed(&text(row)).to_owned())
                .collect();
            while texts.last().is_some_and(|text| text.trim().is_empty()) {
                texts.pop();
            }
            let tail = screen.tail(ALL);
            let tail: Vec<&str> = tail.split('\n').map(trimmed).collect();
            let tail = if tail == [""] { Vec::new() } else { tail };
            assert_eq!(texts, tail, "{name} {label}");
            rows_read += rows.len();
        });
    }
    assert!(rows_read > 25_000, "{rows_read}");
}

/// The probes whose text agrees but whose cursor does not: vt100 counts these emoji two columns
/// wide (its newer width table), and leaves the cursor's column alone on IL where xterm moves it
/// to the first column.
const PROBES_WITH_THE_CURSOR_ELSEWHERE: [&str; 3] = [
    "emoji newer than Unicode 11",
    "emoji with VS16",
    "insert and delete",
];

#[test]
fn the_cursor_is_where_xterm_has_it_where_the_tails_agree() {
    for (name, differing, elsewhere) in [
        ("session-80x24", &[][..], &[][..]),
        ("transcribed-80x24", &[][..], &[][..]),
        (
            "probes-80x24",
            &PROBES_READ_OTHERWISE[..],
            &PROBES_WITH_THE_CURSOR_ELSEWHERE[..],
        ),
    ] {
        let tape = Tape::read(name);
        let cursors = tape.oracle_cursors();
        let mut found = Vec::new();
        tape.play(whole, |index, label, _, screen| {
            let (cols, _) = screen.size();
            let [col, row] = cursors[index];
            let cursor = screen.cursor();
            if !differing.contains(&label) && (cursor.row, cursor.col) != (row, col.min(cols - 1)) {
                found.push(label.to_owned());
            }
        });
        found.sort_unstable();
        assert_eq!(found, elsewhere, "{name}");
    }
}

fn lines(screen: &mut Screen, lines: std::ops::Range<usize>) {
    for line in lines {
        screen.feed(format!("line {line}\r\n").as_bytes());
    }
}

#[test]
fn reads_the_rows_scrolled_off_oldest_first_and_on_into_the_screen() {
    let mut screen = Screen::with_scrollback(10, 4, 100).unwrap();
    lines(&mut screen, 0..20);
    assert_eq!(screen.scrollback_len(), 17);
    let all = screen.rows(0, usize::MAX);
    let mut expected: Vec<String> = (0..20).map(|line| format!("line {line}")).collect();
    expected.push(String::new());
    assert_eq!(all.iter().map(text).collect::<Vec<_>>(), expected);
    for from in 0..=all.len() + 1 {
        for count in 0..=all.len() + 1 {
            let end = (from + count).min(all.len());
            assert_eq!(
                screen.rows(from, count),
                all[from.min(end)..end],
                "rows({from}, {count})"
            );
        }
    }
    assert_eq!(screen.rows(usize::MAX, usize::MAX), []);
}

#[test]
fn reads_only_the_scrollback_it_keeps() {
    let mut screen = Screen::with_scrollback(10, 4, 5).unwrap();
    lines(&mut screen, 0..20);
    assert_eq!(screen.scrollback_len(), 5);
    let texts: Vec<String> = screen.rows(0, ALL).iter().map(text).collect();
    assert_eq!(
        texts,
        [
            "line 12", "line 13", "line 14", "line 15", "line 16", "line 17", "line 18", "line 19",
            ""
        ]
    );
}

#[test]
fn a_line_wraps_from_the_scrollback_into_the_screen() {
    let mut screen = Screen::with_scrollback(5, 2, 100).unwrap();
    screen.feed(b"abcdefghijk");
    let rows = screen.rows(0, ALL);
    assert_eq!(
        rows.iter().map(text).collect::<Vec<_>>(),
        ["abcde", "fghij", "k"]
    );
    assert_eq!(
        rows.iter().map(|row| row.is_wrapped).collect::<Vec<_>>(),
        [true, true, false]
    );
}

#[test]
fn reads_only_the_alternate_screen_while_it_is_on() {
    let mut screen = Screen::with_scrollback(10, 3, 100).unwrap();
    lines(&mut screen, 0..10);
    assert!(!screen.is_alternate());
    assert_eq!(screen.scrollback_len(), 8);
    screen.feed(b"\x1b[?1049h\x1b[2;1Hfull");
    assert!(screen.is_alternate());
    assert_eq!(screen.scrollback_len(), 0);
    let texts: Vec<String> = screen.rows(0, ALL).iter().map(text).collect();
    assert_eq!(texts, ["", "full", ""]);
    screen.feed(b"\x1b[?1049l");
    assert!(!screen.is_alternate());
    assert_eq!(screen.scrollback_len(), 8);
    assert_eq!(text(&screen.rows(0, 1)[0]), "line 0");
}
