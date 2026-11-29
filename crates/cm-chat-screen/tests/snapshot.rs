//! A screen drawn from another's snapshot in a fresh terminal reads as that one at every
//! checkpoint of every tape, and goes on reading the same as the rest of the tape arrives,
//! resizes included.

mod common;

use cm_chat_screen::Screen;
use common::{ALL, Event, Tape};

const TAPES: [&str; 6] = [
    "session-80x24",
    "transcribed-80x24",
    "probes-80x24",
    "resize-80x24-120x40-80x24-60x20",
    "resize-history-120x30-60x30",
    "redraw-120x40-80x24",
];

fn redrawn(screen: &Screen) -> Screen {
    let (cols, rows) = screen.size();
    let mut fresh = Screen::new(cols, rows).expect("the screen's own size");
    fresh.feed(b"\x1b[41mwhat the window showed before\r\n");
    fresh.feed(&screen.snapshot());
    fresh
}

fn apply(screen: &mut Screen, event: &Event) {
    match event {
        Event::Output(bytes) => screen.feed(bytes),
        Event::Resize { cols, rows } => screen
            .resize(*cols, *rows)
            .expect("a tape's sizes are valid"),
        Event::Checkpoint { .. } => {}
    }
}

#[test]
fn a_snapshot_redraws_every_checkpoint_of_every_tape() {
    let mut compared = 0;
    for name in TAPES {
        let tape = Tape::read(name);
        tape.play(common::whole, |index, label, _, screen| {
            let fresh = redrawn(screen);
            assert_eq!(fresh.tail(ALL), screen.tail(ALL), "{name} {index} {label}");
            assert_eq!(
                fresh.snapshot(),
                screen.snapshot(),
                "{name} {index} {label}"
            );
            compared += 1;
        });
    }
    assert_eq!(compared, 182 + 75 + 45 + 49 + 3 + 73);
}

#[test]
fn a_screen_redrawn_at_a_checkpoint_reads_the_rest_of_the_tape_the_same() {
    let mut compared = 0;
    for name in TAPES {
        let tape = Tape::read(name);
        let starts = tape
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| matches!(event, Event::Checkpoint { .. }))
            .map(|(at, _)| at)
            .step_by(8);
        for start in starts {
            let mut original = Screen::new(tape.cols, tape.rows).expect("a tape's size");
            tape.events[..start]
                .iter()
                .for_each(|event| apply(&mut original, event));
            let mut fresh = redrawn(&original);
            for event in &tape.events[start..] {
                apply(&mut original, event);
                apply(&mut fresh, event);
                if let Event::Checkpoint { label, .. } = event {
                    let at = format!("{name}, redrawn at event {start}, read at {label:?}");
                    assert_eq!(fresh.tail(ALL), original.tail(ALL), "{at}");
                    assert_eq!(fresh.snapshot(), original.snapshot(), "{at}");
                    compared += 1;
                }
            }
        }
    }
    assert!(compared > 1000, "{compared}");
}
