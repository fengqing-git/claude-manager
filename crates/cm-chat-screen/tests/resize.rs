//! The rule of `Screen::is_tail_redrawn` on recorded resizes. vt100 cuts rows where xterm
//! reflows them, so between a resize and the CLI's redraw, and for history the CLI never
//! redraws, a parser can conclude otherwise than the app. Wherever the rule trusts a tail, every
//! parser concludes there what it concludes on xterm's.

mod common;

use cm_chat_screen::confirm_dialog::{self, dialog_at_bottom};
use cm_chat_screen::fast_mode::{self, FastScreen};
use cm_chat_screen::image_marker::{self, attached_images};
use cm_chat_screen::mode_footer::{self, parse_mode};
use cm_chat_screen::model_dialog::{self, parse_model_dialog};
use cm_chat_screen::ultracode::{self, find_outcomes, parse_ultracode_outcome};
use common::{ALL, Tape, whole, xterm_tail};

/// A parser's conclusion on a tail, written out for comparison.
type Conclude = fn(&str) -> String;

/// Each parser with the rows it reads.
const PARSERS: [(&str, usize, Conclude); 6] = [
    ("mode", mode_footer::TAIL_ROWS, |tail| {
        format!("{:?}", parse_mode(tail))
    }),
    ("images", image_marker::TAIL_ROWS, |tail| {
        attached_images(tail).to_string()
    }),
    ("dialog", confirm_dialog::TAIL_ROWS, |tail| {
        format!("{:?}", dialog_at_bottom(tail))
    }),
    ("models", model_dialog::TAIL_ROWS, |tail| {
        format!("{:?}", parse_model_dialog(tail))
    }),
    ("ultracode", ultracode::TAIL_ROWS, |tail| {
        format!("{:?}", find_outcomes(tail))
    }),
    ("fast", fast_mode::TAIL_ROWS, |tail| {
        format!("{:?}", FastScreen::read(tail))
    }),
];

#[derive(Default)]
struct Count {
    trusted: usize,
    differing_and_distrusted: usize,
}

/// Checks the rule at every checkpoint of `tape` and counts what it trusted.
fn check(tape: &Tape) -> Count {
    let oracle = tape.oracle();
    let mut count = Count::default();
    tape.play(whole, |index, label, _, screen| {
        for (name, rows, conclude) in PARSERS {
            let rust = conclude(&screen.tail(rows));
            let xterm = conclude(&xterm_tail(&oracle[index], rows));
            if screen.is_tail_redrawn(rows) {
                assert_eq!(
                    rust, xterm,
                    "{} at {label:?}: {name} trusted, but not what the app reads",
                    tape.name
                );
                count.trusted += 1;
            } else {
                count.differing_and_distrusted += usize::from(rust != xterm);
            }
        }
    });
    count
}

#[test]
fn trusts_no_tail_that_concludes_otherwise_than_the_app_while_the_cli_redraws_only_its_box() {
    let tape = Tape::read("resize-80x24-120x40-80x24-60x20");
    let count = check(&tape);
    // Back at 80x24 before the redraw, the footer is gone here and still there in xterm.
    assert!(count.differing_and_distrusted > 0);
    assert!(count.trusted > 0);
    // The history right above the box stays as vt100 cut it, inside even the footer's six
    // rows: after the first resize nothing on this tape is trusted again.
    let mut is_resized = false;
    tape.play(whole, |_, label, expect, screen| {
        is_resized |= expect.before_redraw;
        assert_eq!(
            screen.is_tail_redrawn(mode_footer::TAIL_ROWS),
            !is_resized,
            "{label:?}"
        );
    });
    assert!(is_resized);
}

#[test]
fn trusts_every_tail_once_the_cli_has_redrawn_everything() {
    let tape = Tape::read("redraw-120x40-80x24");
    check(&tape);
    let oracle = tape.oracle();
    let mut is_redrawn = false;
    tape.play(whole, |index, label, expect, screen| {
        if expect.before_redraw {
            assert!(!screen.is_tail_redrawn(ALL), "{label:?}");
            is_redrawn = true;
        } else if is_redrawn {
            assert!(screen.is_tail_redrawn(ALL), "{label:?}");
            assert_eq!(
                screen.tail(ALL),
                xterm_tail(&oracle[index], ALL),
                "{label:?}"
            );
        }
    });
    assert!(is_redrawn);
}

#[test]
fn distrusts_history_a_narrower_screen_cut_and_the_cli_never_redrew() {
    let tape = Tape::read("resize-history-120x30-60x30");
    let oracle = tape.oracle();
    let mut seen = 0;
    tape.play(whole, |index, label, expect, screen| {
        let rows = ultracode::TAIL_ROWS;
        if !expect.before_redraw {
            assert!(screen.is_tail_redrawn(rows), "{label:?}");
            return;
        }
        // The refusal reads `…/config, w` here where the app reads it whole.
        assert_ne!(
            parse_ultracode_outcome(&screen.tail(rows)),
            parse_ultracode_outcome(&xterm_tail(&oracle[index], rows)),
            "{label:?}"
        );
        assert!(!screen.is_tail_redrawn(rows), "{label:?}");
        seen += 1;
    });
    assert_eq!(seen, 2);
    check(&tape);
}
