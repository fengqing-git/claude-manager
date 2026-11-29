//! The screen does not depend on how the output is cut into pieces: random piece sizes anywhere
//! in the stream, inside escape sequences and inside multi-byte UTF-8, single bytes, and every
//! split position of chosen stretches.

mod common;

use cm_chat_screen::Screen;
use common::{ALL, Event, Pieces, Tape, whole, xterm_tail};

/// The tails a parser reads, and the whole screen.
const ROWS: [usize; 6] = [6, 12, 30, 40, 200, ALL];

#[derive(Debug, PartialEq, Eq)]
struct Reading {
    tail: String,
    is_redrawn: [bool; ROWS.len()],
    /// The rest the spike compared and more: the cursor, attributes, scrollback and modes.
    snapshot: String,
}

fn reading(screen: &Screen) -> Reading {
    Reading {
        tail: screen.tail(ALL),
        is_redrawn: ROWS.map(|rows| screen.is_tail_redrawn(rows)),
        snapshot: String::from_utf8_lossy(&screen.snapshot()).into_owned(),
    }
}

fn whole_readings(tape: &Tape) -> Vec<Reading> {
    let mut readings = Vec::new();
    tape.play(whole, |_, _, _, screen| readings.push(reading(screen)));
    readings
}

/// Plays a tape with the output between two checkpoints or resizes joined and cut into pieces of
/// `1..=largest` bytes, so pieces also straddle the program's own writes.
fn readings_in_pieces(tape: &Tape, pieces: &mut Pieces, largest: usize) -> Vec<Reading> {
    let mut screen = Screen::new(tape.cols, tape.rows).expect("a tape's size is valid");
    let mut pending: Vec<u8> = Vec::new();
    let mut readings = Vec::new();
    let mut flush = |screen: &mut Screen, pending: &mut Vec<u8>| {
        let mut start = 0;
        while start < pending.len() {
            let end = (start + pieces.next(largest)).min(pending.len());
            screen.feed(&pending[start..end]);
            start = end;
        }
        pending.clear();
    };
    for event in &tape.events {
        match event {
            Event::Output(bytes) => pending.extend_from_slice(bytes),
            Event::Resize { cols, rows } => {
                flush(&mut screen, &mut pending);
                screen
                    .resize(*cols, *rows)
                    .expect("a tape's sizes are valid");
            }
            Event::Checkpoint { .. } => {
                flush(&mut screen, &mut pending);
                readings.push(reading(&screen));
            }
        }
    }
    readings
}

const TAPES: [&str; 6] = [
    "session-80x24",
    "transcribed-80x24",
    "probes-80x24",
    "resize-80x24-120x40-80x24-60x20",
    "resize-history-120x30-60x30",
    "redraw-120x40-80x24",
];

#[test]
fn random_pieces_read_as_whole_writes_on_every_tape() {
    let mut compared = 0;
    for (seed, name) in (0u64..).zip(TAPES) {
        let tape = Tape::read(name);
        let expected = whole_readings(&tape);
        for (round, largest) in (0u64..).zip([1, 2, 3, 7, 64, 4096]) {
            let mut pieces = Pieces::new(seed * 31 + round + 17);
            let found = readings_in_pieces(&tape, &mut pieces, largest);
            assert_eq!(found.len(), expected.len(), "{name}");
            for (index, (one, other)) in found.iter().zip(&expected).enumerate() {
                assert_eq!(
                    one, other,
                    "{name}, checkpoint {index}, pieces of up to {largest} bytes"
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, 6 * (182 + 75 + 45 + 49 + 3 + 73));
}

#[test]
fn single_bytes_read_as_xterm_reads_whole_writes() {
    let tape = Tape::read("session-80x24");
    let oracle = tape.oracle();
    let found = readings_in_pieces(&tape, &mut Pieces::new(1), 1);
    for (index, reading) in found.iter().enumerate() {
        assert_eq!(
            reading.tail,
            xterm_tail(&oracle[index], ALL),
            "checkpoint {index}"
        );
    }
}

/// Every way to cut `bytes` in two reads as the whole; `prefix` sets the screen up first.
fn assert_every_split_reads_the_same(cols: u16, rows: u16, prefix: &[u8], bytes: &[u8]) {
    let mut expected = Screen::new(cols, rows).expect("a valid size");
    expected.feed(prefix);
    expected.feed(bytes);
    let expected = reading(&expected);
    for split in 0..=bytes.len() {
        let mut screen = Screen::new(cols, rows).expect("a valid size");
        screen.feed(prefix);
        screen.feed(&bytes[..split]);
        screen.feed(&bytes[split..]);
        assert_eq!(reading(&screen), expected, "split at {split}");
    }
}

fn output(tape: &Tape) -> Vec<u8> {
    tape.events
        .iter()
        .filter_map(|event| match event {
            Event::Output(bytes) => Some(bytes.as_slice()),
            _ => None,
        })
        .flatten()
        .copied()
        .collect()
}

#[test]
fn every_split_of_the_clis_first_screen_reads_the_same() {
    let tape = Tape::read("session-80x24");
    let bytes = output(&tape);
    assert_every_split_reads_the_same(tape.cols, tape.rows, b"", &bytes[..4000]);
}

/// Where the output between the checkpoint before the first one whose label starts with
/// `label` and the last such checkpoint sits.
fn stretch(tape: &Tape, label: &str) -> (usize, usize) {
    let (mut offset, mut previous) = (0, 0);
    let (mut start, mut end) = (None, 0);
    for event in &tape.events {
        match event {
            Event::Output(bytes) => offset += bytes.len(),
            Event::Checkpoint { label: at, .. } => {
                if at.starts_with(label) {
                    start.get_or_insert(previous);
                    end = offset;
                }
                previous = offset;
            }
            Event::Resize { .. } => {}
        }
    }
    (start.expect("a checkpoint with that label"), end)
}

/// The spike's other stretches: a bracketed paste, a prompt of CJK and emoji, the model
/// dialog and a long session's paste.
#[test]
fn every_split_of_the_spikes_other_stretches_reads_the_same() {
    let tape = Tape::read("session-80x24");
    let bytes = output(&tape);
    for label in [
        "bracketed paste",
        "cjk and emoji prompt",
        "model dialog open",
        "long session 5",
    ] {
        let (start, end) = stretch(&tape, label);
        assert!(end - start > 500, "{label}");
        let (prefix, stretch) = (&bytes[..start], &bytes[start..end]);
        assert_every_split_reads_the_same(tape.cols, tape.rows, prefix, stretch);
    }
}

/// What the CLI's frames are made of: styled rules, CJK and emoji, the spinner's `·` before a
/// space and a wide character (what vte loses when split), titles ended by BEL and by ST,
/// cursor saves, a wide character wrapping at the row end and a bracketed paste being echoed.
fn frame() -> Vec<u8> {
    [
        "\x1b[?2026h\x1b[2K\x1b[1A\x1b[2K\x1b[G",
        "\x1b[38;2;215;119;87m✻\x1b[39m · 思考中… (3s · ↓ 12 tokens)\r\n",
        "\x1b]0;✳ Claude Code\x07\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\\r\n",
        "\x1b[90m────────────────\x1b[39m\r\n",
        "\x1b[1m❯\x1b[22m 你好，世界 😀👍🏽 🇹🇼 é\r\n",
        "\x1b7\x1b[3;5H\x1b[7mx\x1b[27m\x1b8",
        "  ⏵⏵ accept edits on (shift+tab to cycle) · ← for agents ◐ medium\r\n",
        "\x1b[200~pasted\x1b[201~ [Image #1]\x1b[K\r\n",
        "一二三四五六七八九十一二三四五六七八九十中\r\n",
        "\x1b[?2026l",
    ]
    .concat()
    .into_bytes()
}

#[test]
fn every_split_of_a_frame_reads_the_same() {
    assert_every_split_reads_the_same(40, 12, b"", &frame());
}

#[test]
fn every_split_after_a_resize_reads_the_same_and_is_trusted_the_same() {
    let mut prefix = frame();
    prefix.extend_from_slice(b"\x1b[3;1Hold text that the resize cuts off");
    for split in [0, 7, 20, prefix.len()] {
        let mut screen = Screen::new(40, 12).expect("a valid size");
        screen.feed(&prefix[..split]);
        screen.feed(&prefix[split..]);
        screen.resize(30, 10).expect("a valid size");
        let redraw = [&b"\x1b[2J\x1b[H"[..], &frame()].concat();
        let mut pieces = Screen::new(40, 12).expect("a valid size");
        pieces.feed(&prefix);
        pieces.resize(30, 10).expect("a valid size");
        for byte in &redraw {
            pieces.feed(std::slice::from_ref(byte));
        }
        screen.feed(&redraw);
        assert_eq!(reading(&pieces), reading(&screen), "split at {split}");
        assert!(screen.is_tail_redrawn(ALL));
    }
}
