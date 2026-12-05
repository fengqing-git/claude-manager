//! `Screen::fresh_tail` on the recorded tapes and the synthetic resizes: the rows it gives are
//! the rows xterm shows at the bottom of its own tail, which is what lets a parser read them as
//! the app reads xterm's.

mod common;

use cm_chat_screen::{Screen, TrustedTail, confirm_dialog, image_marker};
use common::parsers::PARSERS;
use common::synthetic::{self, Set};
use common::{ALL, Tape, whole, xterm_tail};

const TAPES: [&str; 10] = [
    "session-80x24",
    "transcribed-80x24",
    "resize-80x24-120x40-80x24-60x20",
    "resize-120x40-80x24",
    "resize-200x50-200x30-120x50-200x50",
    "redraw-120x40-80x24",
    "resize-history-120x30-60x30",
    "ink-redraw-80x24",
    "cli-fullscreen-120x40-100x36",
    "cli-inline-120x40-100x36",
];

/// Checks one checkpoint; the number of tails that were fresh only in part.
fn check(screen: &Screen, xterm: &[String], at: &str) -> usize {
    let mut partly = 0;
    let mut sizes: Vec<usize> = PARSERS.iter().map(|parser| parser.rows).collect();
    sizes.dedup();
    for rows in sizes {
        let (fresh, is_whole) = match screen.trusted_tail(rows) {
            Some(TrustedTail::Whole(tail)) => (tail, true),
            Some(TrustedTail::Fresh(fresh)) => (fresh, false),
            None => continue,
        };
        if is_whole {
            assert_eq!(fresh, screen.tail(rows), "{at}");
        }
        let app = xterm_tail(xterm, rows);
        let count = fresh.split('\n').count();
        let app_rows: Vec<&str> = app.split('\n').collect();
        let bottom = app_rows[app_rows.len().saturating_sub(count)..].join("\n");
        assert_eq!(
            fresh, bottom,
            "{at}: the fresh rows of {rows} are xterm's bottom rows"
        );
        partly += usize::from(!is_whole);
    }
    partly
}

#[test]
fn fresh_rows_are_the_rows_xterm_shows_at_the_bottom_on_every_recorded_tape() {
    let mut partly = 0;
    for name in TAPES {
        let tape = Tape::read(name);
        let oracle = tape.oracle();
        tape.play(whole, |index, label, _, screen| {
            partly += check(screen, &oracle[index], &format!("{name} at {label:?}"));
        });
    }
    assert!(partly > 0, "some tails were fresh only in part");
}

#[test]
fn fresh_rows_are_the_rows_xterm_shows_at_the_bottom_after_every_synthetic_resize() {
    let mut partly = 0;
    for name in Set::ALL {
        let set = Set::read(name);
        for resize in &set.resizes {
            for case in &resize.cases {
                let mut screen = Screen::new(set.cols, set.rows).unwrap();
                for event in set.session[..case.after].iter().chain(&case.events) {
                    match event {
                        synthetic::Event::Output(bytes) => screen.feed(bytes),
                        synthetic::Event::Resize { cols, rows } => {
                            screen.resize(*cols, *rows).unwrap();
                        }
                        synthetic::Event::Checkpoint {
                            label,
                            xterm: Some(xterm),
                            ..
                        } => partly += check(&screen, xterm, &format!("{name} at {label:?}")),
                        synthetic::Event::Checkpoint { .. } => {}
                    }
                }
            }
        }
    }
    assert!(partly > 0);
}

#[test]
fn reads_the_box_and_footer_the_cli_redrew_while_the_history_above_stays_cut() {
    let tape = Tape::read("resize-80x24-120x40-80x24-60x20");
    let oracle = tape.oracle();
    let mut redrawn = 0;
    tape.play(whole, |index, label, _, screen| {
        if !label.ends_with(": redrawn") {
            return;
        }
        let rows = confirm_dialog::TAIL_ROWS;
        assert!(!screen.is_tail_redrawn(rows), "{label}");
        let Some(TrustedTail::Fresh(fresh)) = screen.trusted_tail(rows) else {
            panic!("{label}: the redrawn box is fresh");
        };
        let fresh_rows: Vec<&str> = fresh.split('\n').collect();
        assert!(fresh_rows[0].starts_with('╭'), "{label}: {fresh}");
        assert!(fresh_rows.iter().any(|row| row.starts_with('╰')), "{label}");
        assert!(image_marker::is_fresh_enough(&fresh));
        assert!(confirm_dialog::is_fresh_enough(&fresh));
        assert_eq!(
            confirm_dialog::dialog_at_bottom(&fresh),
            confirm_dialog::dialog_at_bottom(&xterm_tail(&oracle[index], rows))
        );
        // The rows above the box are the history vt100 cut: not the app's.
        assert_ne!(
            screen.tail(rows),
            xterm_tail(&oracle[index], rows),
            "{label}"
        );
        redrawn += 1;
    });
    assert_eq!(redrawn, 3);
}

#[test]
fn has_nothing_fresh_where_the_cli_drew_nothing_since_the_resize() {
    let tape = Tape::read("resize-history-120x30-60x30");
    tape.play(whole, |_, label, expect, screen| {
        let fresh = screen.fresh_tail(ALL);
        if expect.before_redraw {
            assert_eq!(fresh, None, "{label}");
        } else {
            assert_eq!(fresh, Some(screen.tail(ALL)), "{label}");
        }
    });
}
