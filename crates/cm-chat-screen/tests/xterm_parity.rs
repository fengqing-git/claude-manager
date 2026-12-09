//! The screen's tail is the app's: at every checkpoint of the recorded tapes, `tail` reads what
//! `readTerminalTail` read from xterm with the same bytes.

mod common;

use common::{ALL, PROBES_READ_OTHERWISE, Tape, whole, xterm_tail};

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

#[test]
fn the_probes_differ_only_where_known() {
    let tape = Tape::read("probes-80x24");
    let mut labels: Vec<String> = differences(&tape)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    labels.sort_unstable();
    assert_eq!(
        labels,
        PROBES_READ_OTHERWISE,
        "of {} probes",
        tape.checkpoint_count()
    );
}
