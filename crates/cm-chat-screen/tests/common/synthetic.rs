//! The synthetic resizes under tests/fixtures/synthetic, written by `record/synthetic.mjs`: the
//! scripted session of the mock CLI at one size, with one resize put in after each of its steps,
//! and the rows xterm read at every checkpoint after it.

use std::path::Path;

use base64::Engine as _;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(untagged)]
enum RawEvent {
    Output {
        o: usize,
    },
    Resize {
        r: [u16; 2],
    },
    Checkpoint {
        c: String,
        #[serde(default)]
        x: Option<Vec<i64>>,
        #[serde(default)]
        b: bool,
    },
}

#[derive(Deserialize)]
struct RawCase {
    after: usize,
    events: Vec<RawEvent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawResize {
    to: [u16; 2],
    is_nudged: bool,
    cases: Vec<RawCase>,
}

#[derive(Deserialize)]
struct RawSet {
    name: String,
    cols: u16,
    rows: u16,
    chunks: Vec<String>,
    rows_seen: Vec<String>,
    session: Vec<RawEvent>,
    resizes: Vec<RawResize>,
}

#[derive(Debug, Clone)]
pub enum Event {
    Output(Vec<u8>),
    Resize {
        cols: u16,
        rows: u16,
    },
    /// `xterm`: the rows xterm read there, down to its last row of text; none in the session.
    Checkpoint {
        label: String,
        xterm: Option<Vec<String>>,
        is_before_redraw: bool,
    },
}

pub struct Case {
    /// How many of the session's events come before the resize.
    pub after: usize,
    pub events: Vec<Event>,
}

pub struct Resize {
    pub to: (u16, u16),
    pub is_nudged: bool,
    pub cases: Vec<Case>,
}

pub struct Set {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    pub session: Vec<Event>,
    pub resizes: Vec<Resize>,
}

fn decode(raw: Vec<RawEvent>, chunks: &[Vec<u8>], rows_seen: &[String]) -> Vec<Event> {
    let mut previous: Vec<String> = Vec::new();
    raw.into_iter()
        .map(|event| match event {
            RawEvent::Output { o } => Event::Output(chunks[o].clone()),
            RawEvent::Resize { r: [cols, rows] } => Event::Resize { cols, rows },
            RawEvent::Checkpoint { c, x, b } => {
                let xterm = x.map(|encoded| {
                    let mut seen = Vec::new();
                    for code in encoded {
                        match usize::try_from(code) {
                            Ok(index) => seen.push(rows_seen[index].clone()),
                            Err(_) => {
                                let unchanged = usize::try_from(-code).expect("a run length");
                                let at = seen.len();
                                seen.extend_from_slice(&previous[at..at + unchanged]);
                            }
                        }
                    }
                    previous.clone_from(&seen);
                    seen
                });
                Event::Checkpoint {
                    label: c,
                    xterm,
                    is_before_redraw: b,
                }
            }
        })
        .collect()
}

impl Set {
    pub fn read(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/synthetic")
            .join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path).expect("a set written by record/synthetic.mjs");
        let raw: RawSet = serde_json::from_str(&text).expect("a set in the recorder's format");
        let engine = base64::engine::general_purpose::STANDARD;
        let chunks: Vec<Vec<u8>> = raw
            .chunks
            .iter()
            .map(|chunk| engine.decode(chunk).expect("base64 output"))
            .collect();
        let session = decode(raw.session, &chunks, &raw.rows_seen);
        let resizes = raw
            .resizes
            .into_iter()
            .map(|resize| Resize {
                to: (resize.to[0], resize.to[1]),
                is_nudged: resize.is_nudged,
                cases: resize
                    .cases
                    .into_iter()
                    .map(|case| Case {
                        after: case.after,
                        events: decode(case.events, &chunks, &raw.rows_seen),
                    })
                    .collect(),
            })
            .collect();
        Self {
            name: raw.name,
            cols: raw.cols,
            rows: raw.rows,
            session,
            resizes,
        }
    }

    pub const ALL: [&str; 3] = ["session-80x24", "session-120x40", "session-200x50"];
}
