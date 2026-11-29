//! The terminal tapes and xterm answers of `cm-chat-screen` (its tests/fixtures), played through
//! a `ScreenWatcher` on a clock the test drives.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Deserialize;

use crate::conversation::Observation;
use crate::watch::{Interest, ScreenFact, ScreenWatcher};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../cm-chat-screen/tests/fixtures")
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expect {
    pub mode: Option<String>,
    pub models: Option<Vec<String>>,
    pub images_at_least: Option<usize>,
    pub ultracode: Option<String>,
    pub fast: Option<String>,
    #[serde(default)]
    pub before_redraw: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawEvent {
    Output { o: String },
    Resize { r: [u16; 2] },
    Checkpoint { c: String, expect: Option<Expect> },
}

#[derive(Debug, Clone)]
pub enum Event {
    Output(Vec<u8>),
    Resize(u16, u16),
    Checkpoint { label: String, expect: Expect },
}

pub struct Tape {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    pub events: Vec<Event>,
}

impl Tape {
    pub fn read(name: &str) -> Self {
        #[derive(Deserialize)]
        struct Raw {
            cols: u16,
            rows: u16,
            events: Vec<RawEvent>,
        }
        let path = fixtures().join("tapes").join(format!("{name}.json"));
        let raw: Raw = serde_json::from_str(&std::fs::read_to_string(path).expect("a tape"))
            .expect("a tape in its format");
        let engine = base64::engine::general_purpose::STANDARD;
        let events = raw
            .events
            .into_iter()
            .map(|event| match event {
                RawEvent::Output { o } => Event::Output(engine.decode(o).expect("base64")),
                RawEvent::Resize { r: [cols, rows] } => Event::Resize(cols, rows),
                RawEvent::Checkpoint { c, expect } => Event::Checkpoint {
                    label: c,
                    expect: expect.unwrap_or_default(),
                },
            })
            .collect();
        Self {
            name: name.to_owned(),
            cols: raw.cols,
            rows: raw.rows,
            events,
        }
    }

    /// The rows xterm showed at each checkpoint.
    pub fn oracle(&self) -> Vec<Vec<String>> {
        #[derive(Deserialize)]
        struct Checkpoint {
            rows: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Oracle {
            checkpoints: Vec<Checkpoint>,
        }
        let path = fixtures()
            .join("oracle")
            .join(format!("{}.json", self.name));
        let oracle: Oracle = serde_json::from_str(&std::fs::read_to_string(path).expect("oracle"))
            .expect("an oracle in its format");
        oracle
            .checkpoints
            .into_iter()
            .map(|seen| seen.rows)
            .collect()
    }
}

/// `screenTail` over xterm's rows.
pub fn xterm_tail(rows: &[String], count: usize) -> String {
    let is_blank = |row: &String| row.trim().is_empty();
    let end = rows
        .iter()
        .rposition(|row| !is_blank(row))
        .map_or(0, |last| last + 1);
    rows[end.saturating_sub(count)..end].join("\n")
}

pub fn every_fact() -> Interest {
    ScreenFact::ALL.into_iter().collect()
}

/// How a tape's output reaches the watcher: cut into pieces, each `gap` after the last, and
/// whether a poll is tried after each piece.
pub trait Cutter {
    fn pieces(&mut self, bytes: &[u8]) -> Vec<(Duration, Vec<u8>)>;

    fn polls_between(&self) -> bool {
        true
    }
}

/// Each output whole, polled only at checkpoints, where xterm's answers are known.
pub struct Whole;

impl Cutter for Whole {
    fn pieces(&mut self, bytes: &[u8]) -> Vec<(Duration, Vec<u8>)> {
        vec![(Duration::ZERO, bytes.to_vec())]
    }

    fn polls_between(&self) -> bool {
        false
    }
}

/// What the watcher said at each checkpoint of a tape it was fed with `interest`.
pub struct Played {
    pub said: Vec<(String, Vec<Observation>)>,
}

/// The output pauses at a checkpoint: the watcher is polled whenever it asks, for up to a second.
pub fn pause(watcher: &mut ScreenWatcher, now: &mut Instant) -> Vec<Observation> {
    let until = *now + Duration::from_secs(1);
    let mut said = Vec::new();
    while let Some(due) = watcher.next_poll().filter(|due| *due <= until) {
        *now = (*now).max(due);
        said.extend(watcher.poll(*now));
    }
    *now = until;
    said
}

/// Plays `tape`: each output arrives cut as `cutter` cuts it, with a poll tried after every
/// piece; at each checkpoint the output pauses and the watcher is polled when it asks.
pub fn play(tape: &Tape, interest: Interest, cutter: &mut dyn Cutter) -> Played {
    let start = Instant::now();
    let mut now = start;
    let mut watcher = ScreenWatcher::new(tape.cols, tape.rows).expect("a tape's size");
    watcher.set_interest(now, interest);
    let mut said = Vec::new();
    let mut pending = Vec::new();
    for event in &tape.events {
        match event {
            Event::Output(bytes) => {
                for (gap, piece) in cutter.pieces(bytes) {
                    now += gap;
                    watcher.feed(now, &piece);
                    if cutter.polls_between() {
                        pending.extend(watcher.poll(now));
                    }
                }
            }
            Event::Resize(cols, rows) => watcher.resize(now, *cols, *rows).expect("a valid size"),
            Event::Checkpoint { label, .. } => {
                pending.extend(pause(&mut watcher, &mut now));
                said.push((label.clone(), std::mem::take(&mut pending)));
            }
        }
    }
    Played { said }
}
