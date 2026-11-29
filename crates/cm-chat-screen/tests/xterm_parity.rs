//! The screen's tail is the app's: at every checkpoint of the recorded tapes, `tail` reads what
//! `readTerminalTail` read from xterm with the same bytes.

mod common;

use common::{ALL, Tape, whole, xterm_tail};

/// The checkpoints where the tails differ, as "label: vt100 | xterm".
fn differences(tape: &Tape) -> Vec<(String, String)> {
    let oracle = tape.oracle();
    assert_eq!(oracle.len(), tape.checkpoint_count(), "{}", tape.name);
    let mut found = Vec::new();
    tape.play(whole, |index, label, _, screen| {
        let rust = screen.tail(ALL);
        let xterm = xterm_tail(&oracle[index], ALL);
        if rust != xterm {
            found.push((label.to_owned(), format!("vt100 {rust:?}\nxterm {xterm:?}")));
        }
    });
    found
}

#[test]
fn every_checkpoint_of_the_mock_clis_session_reads_as_xterm_reads_it() {
    let tape = Tape::read("session-80x24");
    let found = differences(&tape);
    assert!(found.is_empty(), "{found:#?}");
    assert_eq!(tape.checkpoint_count(), 182);
}

#[test]
fn every_transcribed_real_cli_screen_reads_as_xterm_reads_it() {
    let tape = Tape::read("transcribed-80x24");
    let found = differences(&tape);
    assert!(found.is_empty(), "{found:#?}");
    assert_eq!(tape.checkpoint_count(), 75);
}

/// The probes where vt100 and xterm read differently. Wider emoji and VS16 sequences come from
/// vt100's newer width table, which the CLI's own frame does not use.
const KNOWN: [&str; 14] = [
    "C1 controls as UTF-8",
    "DEC line drawing charset",
    "VS16 emoji filling a row",
    "VS16 emoji, then a column move",
    "autowrap off",
    "combining marks",
    "insert mode",
    "newer emoji filling a row",
    "newer emoji, then a column move",
    "orphaned right half at the row end",
    "pending wrap then CUU",
    "pending wrap then backspace",
    "replacement character",
    "zero width characters",
];

#[test]
fn the_probes_differ_only_where_known() {
    let tape = Tape::read("probes-80x24");
    let mut labels: Vec<String> = differences(&tape)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    labels.sort_unstable();
    assert_eq!(labels, KNOWN, "of {} probes", tape.checkpoint_count());
}
