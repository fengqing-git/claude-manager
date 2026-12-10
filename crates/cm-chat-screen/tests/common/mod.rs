//! The byte tapes and xterm answers under tests/fixtures, recorded by an earlier prototype: each
//! tape is the output of the mock CLI, or of transcribed real-CLI screens, with the resizes and
//! checkpoints in between; the oracle holds the rows `@xterm/headless` 6.0.0 with the Unicode 11
//! widths read at each checkpoint, as the app's `readTerminalTail` reads them.
#![allow(dead_code)]

pub mod parsers;
pub mod rows;
pub mod synthetic;

use std::path::{Path, PathBuf};

use base64::Engine as _;
use cm_chat_screen::Screen;
use serde::Deserialize;

/// More rows than any tape's screen has: the whole screen's tail.
pub const ALL: usize = 10_000;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// What a checkpoint of the mock CLI says should be read there.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expect {
    pub mode: Option<String>,
    pub models: Option<Vec<String>>,
    pub images_at_least: Option<usize>,
    pub ultracode: Option<String>,
    pub fast: Option<String>,
    pub fast_refusal: Option<String>,
    #[serde(default)]
    pub before_redraw: bool,
    pub screen: Option<String>,
    pub variant: Option<String>,
    #[serde(default)]
    pub fits: bool,
    pub source: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawEvent {
    Output {
        o: String,
    },
    Resize {
        r: [u16; 2],
    },
    Checkpoint {
        c: String,
        expect: Option<Box<Expect>>,
    },
}

#[derive(Debug, Clone)]
pub enum Event {
    Output(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Checkpoint { label: String, expect: Box<Expect> },
}

#[derive(Deserialize)]
struct OracleCheckpoint {
    rows: Vec<String>,
    cursor: [u16; 2],
}

#[derive(Deserialize)]
struct RawTape {
    name: String,
    cols: u16,
    rows: u16,
    events: Vec<RawEvent>,
}

#[derive(Debug, Clone)]
pub struct Tape {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    pub events: Vec<Event>,
}

impl Tape {
    pub fn read(name: &str) -> Self {
        let path = fixtures().join("tapes").join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path).expect("a tape copied from the spike");
        let raw: RawTape = serde_json::from_str(&text).expect("a tape in the recorder's format");
        let engine = base64::engine::general_purpose::STANDARD;
        let events = raw
            .events
            .into_iter()
            .map(|event| match event {
                RawEvent::Output { o } => Event::Output(engine.decode(o).expect("base64 output")),
                RawEvent::Resize { r: [cols, rows] } => Event::Resize { cols, rows },
                RawEvent::Checkpoint { c, expect } => Event::Checkpoint {
                    label: c,
                    expect: expect.unwrap_or_default(),
                },
            })
            .collect();
        Self {
            name: raw.name,
            cols: raw.cols,
            rows: raw.rows,
            events,
        }
    }

    /// The rows xterm read at each checkpoint, in order.
    pub fn oracle(&self) -> Vec<Vec<String>> {
        self.oracle_checkpoints()
            .into_iter()
            .map(|snapshot| snapshot.rows)
            .collect()
    }

    /// Where xterm had the cursor at each checkpoint, in order: `[col, row]`, the column one
    /// past the last while the cursor waits to wrap.
    pub fn oracle_cursors(&self) -> Vec<[u16; 2]> {
        self.oracle_checkpoints()
            .into_iter()
            .map(|snapshot| snapshot.cursor)
            .collect()
    }

    fn oracle_checkpoints(&self) -> Vec<OracleCheckpoint> {
        #[derive(Deserialize)]
        struct Oracle {
            checkpoints: Vec<OracleCheckpoint>,
        }
        let path = fixtures()
            .join("oracle")
            .join(format!("{}.json", self.name));
        let text = std::fs::read_to_string(&path).expect("an oracle copied from the spike");
        let oracle: Oracle = serde_json::from_str(&text).expect("an oracle in its format");
        oracle.checkpoints
    }

    pub fn checkpoint_count(&self) -> usize {
        self.events
            .iter()
            .filter(|event| matches!(event, Event::Checkpoint { .. }))
            .count()
    }

    /// Plays the tape, handing each output event to `feed` to cut as it likes, and calls
    /// `check` at every checkpoint with its index.
    pub fn play(
        &self,
        mut feed: impl FnMut(&mut Screen, &[u8]),
        mut check: impl FnMut(usize, &str, &Expect, &Screen),
    ) {
        let mut screen = Screen::new(self.cols, self.rows).expect("a tape's size is valid");
        let mut index = 0;
        for event in &self.events {
            match event {
                Event::Output(bytes) => feed(&mut screen, bytes),
                Event::Resize { cols, rows } => {
                    screen
                        .resize(*cols, *rows)
                        .expect("a tape's sizes are valid");
                }
                Event::Checkpoint { label, expect } => {
                    check(index, label, expect, &screen);
                    index += 1;
                }
            }
        }
    }
}

/// The probes where vt100 and xterm read differently. Wider emoji and VS16 sequences come from
/// vt100's newer width table, which the CLI's own frame does not use.
pub const PROBES_READ_OTHERWISE: [&str; 14] = [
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

pub fn whole(screen: &mut Screen, bytes: &[u8]) {
    screen.feed(bytes);
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

/// The app's `screenTail` over the rows xterm read.
pub fn xterm_tail(rows: &[String], count: usize) -> String {
    let mut end = rows.len();
    while end > 0 && rows[end - 1].trim_matches(is_js_space).is_empty() {
        end -= 1;
    }
    rows[end.saturating_sub(count)..end].join("\n")
}

/// xorshift: reproducible piece sizes without another dependency.
pub struct Pieces(u64);

impl Pieces {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// A size from 1 to `largest`.
    pub fn next(&mut self, largest: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let largest = u64::try_from(largest).expect("a piece size fits in u64");
        1 + usize::try_from(self.0 % largest).expect("below a usize")
    }
}
