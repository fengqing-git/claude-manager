//! `Screen::snapshot_within`, the snapshot cut down to a size by leaving out the oldest rows of
//! the scrollback: a fresh screen fed it reads every row it kept, and the cursor, as the original
//! does, and goes on doing so as the rest of the tape arrives in pieces of any size.

mod common;

use cm_chat_screen::Screen;
use common::{Event, Pieces, Tape};

/// The scrollback the daemon keeps of a terminal for a phone, and the phone of its own copy.
const DAEMON_ROWS: usize = 300;
const PHONE_ROWS: usize = 1000;

const TAPES: [&str; 8] = [
    "session-80x24",
    "transcribed-80x24",
    "probes-80x24",
    "ink-redraw-80x24",
    "cli-inline-120x40-100x36",
    "redraw-120x40-80x24",
    "resize-80x24-120x40-80x24-60x20",
    "resize-history-120x30-60x30",
];

fn apply(screen: &mut Screen, event: &Event) {
    match event {
        Event::Output(bytes) => screen.feed(bytes),
        Event::Resize { cols, rows } => screen
            .resize(*cols, *rows)
            .expect("a tape's sizes are valid"),
        Event::Checkpoint { .. } => {}
    }
}

/// The daemon's screen after the tape's first `events`.
fn played(tape: &Tape, events: usize, scrollback: usize) -> Screen {
    let mut screen =
        Screen::with_scrollback(tape.cols, tape.rows, scrollback).expect("a tape's size");
    for event in &tape.events[..events] {
        apply(&mut screen, event);
    }
    screen
}

/// Where every `step`-th checkpoint of the tape is among its events.
fn checkpoints(tape: &Tape, step: usize) -> Vec<usize> {
    tape.events
        .iter()
        .enumerate()
        .filter(|(_, event)| matches!(event, Event::Checkpoint { .. }))
        .map(|(at, _)| at)
        .step_by(step)
        .collect()
}

/// The phone's screen, once a daemon whose screen is `original` sent it `snapshot`.
fn fed(original: &Screen, snapshot: &[u8]) -> Screen {
    let (cols, rows) = original.size();
    let mut fresh = Screen::with_scrollback(cols, rows, PHONE_ROWS).expect("the screen's size");
    fresh.feed(b"\x1b[41mwhat the window showed before\r\n");
    fresh.feed(snapshot);
    fresh
}

/// `copy` reads as `original` in its mode, its cursor and every row both have: the screen and
/// the newest rows of the scrollback.
fn assert_reads_alike(copy: &Screen, original: &Screen, at: &str) {
    assert_eq!(copy.size(), original.size(), "{at}");
    assert_eq!(copy.is_alternate(), original.is_alternate(), "{at}");
    assert_eq!(copy.cursor(), original.cursor(), "{at}");
    let kept = copy.scrollback_len().min(original.scrollback_len());
    let (_, height) = original.size();
    let count = kept + usize::from(height);
    let copied = copy.rows(copy.scrollback_len() - kept, count);
    let originals = original.rows(original.scrollback_len() - kept, count);
    assert_eq!(copied.len(), count, "{at}");
    if let Some(index) = (0..count).find(|&index| copied[index] != originals[index]) {
        panic!(
            "{at}: row {index} of {count} reads {:?}\nwhere the original reads {:?}",
            copied[index], originals[index]
        );
    }
}

#[test]
fn is_the_whole_snapshot_when_that_fits() {
    let mut compared = 0;
    for name in TAPES {
        let tape = Tape::read(name);
        for at in checkpoints(&tape, 4) {
            let original = played(&tape, at, DAEMON_ROWS);
            let whole = original.snapshot();
            assert_eq!(original.snapshot_within(whole.len()), whole, "{name} {at}");
            assert_eq!(original.snapshot_within(usize::MAX), whole, "{name} {at}");
            compared += 1;
        }
    }
    assert!(compared > 100, "{compared}");
}

#[test]
fn leaves_out_the_oldest_rows_that_do_not_fit() {
    let (mut cut, mut kept_some) = (0, 0);
    for name in TAPES {
        let tape = Tape::read(name);
        for at in checkpoints(&tape, 5) {
            let original = played(&tape, at, DAEMON_ROWS);
            if original.is_alternate() || original.scrollback_len() == 0 {
                continue;
            }
            let whole = original.snapshot().len();
            let alone = original.snapshot_within(0).len();
            let mut kept_before = 0;
            for max in [
                alone,
                alone + (whole - alone) / 3,
                (alone + whole) / 2,
                whole - 1,
            ] {
                let within = original.snapshot_within(max);
                assert!(
                    within.len() <= max,
                    "{name} {at}: {} over {max}",
                    within.len()
                );
                let copy = fed(&original, &within);
                let kept = copy.scrollback_len();
                assert!(kept < original.scrollback_len(), "{name} {at} within {max}");
                assert!(kept >= kept_before, "{name} {at} within {max}");
                assert_reads_alike(&copy, &original, &format!("{name} {at} within {max}"));
                kept_before = kept;
                cut += 1;
                if kept > 0 {
                    kept_some += 1;
                }
            }
        }
    }
    assert!(cut > 100, "{cut}");
    assert!(kept_some > 50, "{kept_some}");
}

/// The tapes that never resize, so that a screen keeping no scrollback has the same screen.
#[test]
fn is_the_screen_alone_when_nothing_more_fits() {
    let mut compared = 0;
    for name in ["session-80x24", "transcribed-80x24", "probes-80x24"] {
        let tape = Tape::read(name);
        for at in checkpoints(&tape, 4) {
            let original = played(&tape, at, DAEMON_ROWS);
            let bare = played(&tape, at, 0);
            let alone = original.snapshot_within(0);
            assert_eq!(alone, bare.snapshot(), "{name} {at}");
            assert_eq!(
                original.snapshot_within(alone.len() / 2),
                alone,
                "{name} {at}"
            );
            let copy = fed(&original, &alone);
            assert!(
                copy.scrollback_len() == 0 || copy.is_alternate(),
                "{name} {at}"
            );
            assert_reads_alike(&copy, &original, &format!("{name} {at}"));
            compared += 1;
        }
    }
    assert!(compared > 50, "{compared}");
}

/// A screen fed a cut snapshot reads the rest of the tape alike, cut into random pieces, until
/// a resize makes the screen taller by more rows than it kept: the original pulls rows back out
/// of a scrollback the copy does not have.
#[test]
fn a_screen_fed_a_cut_snapshot_reads_the_rest_of_the_tape_alike() {
    let (mut compared, mut compared_after_a_cut) = (0, 0);
    for (seed, name) in (0u64..).zip(TAPES) {
        let tape = Tape::read(name);
        for (round, start) in (0u64..).zip(checkpoints(&tape, 8)) {
            let mut original = played(&tape, start, DAEMON_ROWS);
            let whole = original.snapshot();
            let alone = original.snapshot_within(0);
            let within = original.snapshot_within((alone.len() + whole.len()) / 2);
            let is_cut = within != whole;
            let mut copy = fed(&original, &within);
            let mut pieces = Pieces::new(seed * 131 + round + 5);
            let largest = [1, 3, 64, 4096][usize::try_from(round % 4).unwrap()];
            for event in &tape.events[start..] {
                match event {
                    Event::Output(bytes) => {
                        original.feed(bytes);
                        let mut from = 0;
                        while from < bytes.len() {
                            let to = (from + pieces.next(largest)).min(bytes.len());
                            copy.feed(&bytes[from..to]);
                            from = to;
                        }
                    }
                    Event::Resize { rows, .. } => {
                        let (_, height) = copy.size();
                        let growth = usize::from(rows.saturating_sub(height));
                        if is_cut
                            && growth > 0
                            && (copy.is_alternate() || copy.scrollback_len() < growth)
                        {
                            break;
                        }
                        apply(&mut original, event);
                        apply(&mut copy, event);
                    }
                    Event::Checkpoint { label, .. } => {
                        let at = format!("{name}, fed at event {start}, read at {label:?}");
                        assert_reads_alike(&copy, &original, &at);
                        compared += 1;
                        if is_cut {
                            compared_after_a_cut += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(compared > 1000, "{compared}");
    assert!(compared_after_a_cut > 500, "{compared_after_a_cut}");
}
