//! The experiment of RESIZE.md: after every resize on the recorded tapes, after a resize put in
//! at every step of the scripted session at several sizes, and on the transcribed real-CLI
//! screens redrawn as Ink would, how much output it takes until each parser may read again,
//! with only `is_tail_redrawn` and with `fresh_tail` as well. Wherever either lets a parser
//! read, it concludes what the app concludes on xterm's rows.
//!
//! `cargo test -p cm-chat-screen --test resize_convergence -- --nocapture` prints the table.

mod common;

use std::collections::BTreeMap;
use std::ops::Range;

use cm_chat_screen::Screen;
use common::parsers::{PARSERS, Source, readable};
use common::synthetic::{self, Set};
use common::{Event as TapeEvent, Tape, xterm_tail};

enum Step {
    Output(Vec<u8>),
    Resize(u16, u16),
    Checkpoint {
        label: String,
        xterm: Option<Vec<String>>,
    },
}

/// Bytes and checkpoints from a resize until a parser could read, if it could.
type Reached = Option<(usize, usize)>;

struct Run {
    cols: u16,
    rows: u16,
    steps: Vec<Step>,
    /// Each starts at a resize; what the program did before it is the screen it starts from.
    episodes: Vec<Range<usize>>,
    /// What each episode is: the step before a resize put in, or a recorded resize's own label.
    labels: Vec<String>,
}

fn recorded(name: &str) -> Run {
    let tape = Tape::read(name);
    let mut oracle = tape.oracle().into_iter();
    let steps: Vec<Step> = tape
        .events
        .iter()
        .map(|event| match event {
            TapeEvent::Output(bytes) => Step::Output(bytes.clone()),
            TapeEvent::Resize { cols, rows } => Step::Resize(*cols, *rows),
            TapeEvent::Checkpoint { label, .. } => Step::Checkpoint {
                label: label.clone(),
                xterm: oracle.next(),
            },
        })
        .collect();
    // A resize the CLI then hears of, as against one before the screen is cleared and drawn anew.
    let starts: Vec<usize> = tape
        .events
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| {
            matches!(pair, [TapeEvent::Resize { .. }, TapeEvent::Checkpoint { expect, .. }]
                if expect.before_redraw)
        })
        .map(|(index, _)| index)
        .collect();
    let mut episodes = Vec::new();
    let mut labels = Vec::new();
    for (number, &start) in starts.iter().enumerate() {
        let end = starts.get(number + 1).copied().unwrap_or(steps.len());
        let end = (start + 1..end)
            .find(|&at| matches!(tape.events[at], TapeEvent::Resize { .. }))
            .unwrap_or(end);
        labels.push(first_label(&steps[start..end]));
        episodes.push(start..end);
    }
    Run {
        cols: tape.cols,
        rows: tape.rows,
        steps,
        episodes,
        labels,
    }
}

fn label_of(step: &Step) -> Option<String> {
    match step {
        Step::Checkpoint { label, .. } => Some(label.clone()),
        _ => None,
    }
}

fn first_label(steps: &[Step]) -> String {
    steps.iter().find_map(label_of).unwrap_or_default()
}

fn last_label(steps: &[Step]) -> String {
    steps.iter().rev().find_map(label_of).unwrap_or_default()
}

fn step_of(event: &synthetic::Event) -> Step {
    match event {
        synthetic::Event::Output(bytes) => Step::Output(bytes.clone()),
        synthetic::Event::Resize { cols, rows } => Step::Resize(*cols, *rows),
        synthetic::Event::Checkpoint { label, xterm, .. } => Step::Checkpoint {
            label: label.clone(),
            xterm: xterm.clone(),
        },
    }
}

/// One run per resize of `set`, each holding all its cases one after the other, every case on a
/// screen played from the start of the session.
fn synthetic_runs(set: &Set) -> Vec<(String, Vec<Run>)> {
    set.resizes
        .iter()
        .map(|resize| {
            let (cols, rows) = resize.to;
            let nudge = if resize.is_nudged { ", nudged" } else { "" };
            let class = format!("{} to {cols}x{rows}{nudge}", set.name);
            let runs = resize
                .cases
                .iter()
                .map(|case| {
                    let mut steps: Vec<Step> =
                        set.session[..case.after].iter().map(step_of).collect();
                    let start = steps.len();
                    let label = last_label(&steps);
                    steps.extend(case.events.iter().map(step_of));
                    let end = steps.len();
                    Run {
                        cols: set.cols,
                        rows: set.rows,
                        steps,
                        episodes: std::iter::once(start..end).collect(),
                        labels: vec![label],
                    }
                })
                .collect();
            (class, runs)
        })
        .collect()
}

struct Episode {
    label: String,
    /// Per parser: (with only `is_tail_redrawn`, with `fresh_tail` as well).
    reached: Vec<(Reached, Reached)>,
    /// Per parser: fresh readings, and those of them that said less than the app's whole tail.
    fresh_readings: Vec<(usize, usize)>,
}

/// Plays `run`, checks every reading either way against xterm, and says when each episode's
/// parsers could first read.
fn measure(run: &Run, name: &str) -> Vec<Episode> {
    let mut screen = Screen::new(run.cols, run.rows).expect("a run's size is valid");
    let mut episodes = Vec::new();
    let mut current: Option<(usize, Episode, usize, usize)> = None;
    for (at, step) in run.steps.iter().enumerate() {
        if let Some(number) = run.episodes.iter().position(|episode| episode.start == at) {
            let episode = Episode {
                label: run.labels[number].clone(),
                reached: vec![(None, None); PARSERS.len()],
                fresh_readings: vec![(0, 0); PARSERS.len()],
            };
            current = Some((number, episode, 0, 0));
        }
        match step {
            Step::Output(bytes) => {
                screen.feed(bytes);
                if let Some((_, _, fed, _)) = &mut current {
                    *fed += bytes.len();
                }
            }
            Step::Resize(cols, rows) => screen.resize(*cols, *rows).expect("a valid size"),
            Step::Checkpoint { label, xterm } => {
                let Some(xterm) = xterm else { continue };
                if let Some((_, _, _, seen)) = &mut current {
                    *seen += 1;
                }
                for (index, parser) in PARSERS.iter().enumerate() {
                    let Some((source, tail)) = readable(&screen, parser, true) else {
                        continue;
                    };
                    let app = (parser.conclude)(&xterm_tail(xterm, parser.rows));
                    let read = (parser.conclude)(&tail);
                    assert!(
                        read.agrees(&app, source == Source::Fresh),
                        "{name} at {label:?}: {} read {read:?} from {source:?} rows, the app {app:?}",
                        parser.name
                    );
                    if let Some((_, episode, fed, seen)) = &mut current {
                        let (whole, fresh) = &mut episode.reached[index];
                        fresh.get_or_insert((*fed, *seen));
                        if source == Source::Whole {
                            whole.get_or_insert((*fed, *seen));
                        } else {
                            let (readings, partial) = &mut episode.fresh_readings[index];
                            *readings += 1;
                            *partial += usize::from(read != app);
                        }
                    }
                }
            }
        }
        let is_last = at + 1 == run.steps.len();
        if let Some((number, ..)) = &current
            && (is_last || run.episodes[*number].end == at + 1)
            && let Some((_, episode, ..)) = current.take()
        {
            episodes.push(episode);
        }
    }
    episodes
}

/// Per class, per parser: how many episodes reached a reading, and the median bytes it took.
type Table = BTreeMap<String, Vec<Episode>>;

fn summary(episodes: &[Episode], parser: usize, is_fresh: bool) -> String {
    let mut bytes: Vec<usize> = episodes
        .iter()
        .filter_map(|episode| {
            let (whole, fresh) = episode.reached[parser];
            if is_fresh { fresh } else { whole }.map(|(fed, _)| fed)
        })
        .collect();
    bytes.sort_unstable();
    match bytes.get(bytes.len() / 2) {
        Some(median) => format!("{}/{} ({median} B)", bytes.len(), episodes.len()),
        None => format!("0/{}", episodes.len()),
    }
}

fn print(table: &Table) {
    let names: Vec<&str> = PARSERS.iter().map(|parser| parser.name).collect();
    println!("| case | {} |", names.join(" | "));
    println!("|---|{}", "---|".repeat(names.len()));
    for (class, episodes) in table {
        let cells: Vec<String> = (0..PARSERS.len())
            .map(|parser| {
                format!(
                    "{} / {}",
                    summary(episodes, parser, false),
                    summary(episodes, parser, true)
                )
            })
            .collect();
        println!("| {class} | {} |", cells.join(" | "));
    }
    for (index, parser) in PARSERS.iter().enumerate() {
        let (readings, partial) = table
            .values()
            .flatten()
            .fold((0, 0), |(all, less), episode| {
                let (readings, partial) = episode.fresh_readings[index];
                (all + readings, less + partial)
            });
        println!(
            "{}: {partial} of {readings} fresh readings said less than the app",
            parser.name
        );
    }
}

fn unreached(episodes: &[Episode], parser: usize) -> Vec<&str> {
    episodes
        .iter()
        .filter(|episode| episode.reached[parser].1.is_none())
        .map(|episode| episode.label.as_str())
        .collect()
}

fn experiment() -> Table {
    let mut table = Table::new();
    for (class, tapes) in [
        (
            "recorded, box redrawn",
            &[
                "resize-80x24-120x40-80x24-60x20",
                "resize-120x40-80x24",
                "resize-200x50-200x30-120x50-200x50",
            ][..],
        ),
        ("recorded, all redrawn", &["redraw-120x40-80x24"][..]),
        (
            "recorded, nothing redrawn",
            &["resize-history-120x30-60x30"][..],
        ),
        ("transcribed, Ink redraw", &["ink-redraw-80x24"][..]),
    ] {
        let episodes = tapes
            .iter()
            .flat_map(|name| measure(&recorded(name), name))
            .collect();
        table.insert(class.to_owned(), episodes);
    }
    for name in Set::ALL {
        for (class, runs) in synthetic_runs(&Set::read(name)) {
            let episodes = runs.iter().flat_map(|run| measure(run, &class)).collect();
            table.insert(class, episodes);
        }
    }
    table
}

fn parser(name: &str) -> usize {
    PARSERS
        .iter()
        .position(|parser| parser.name == name)
        .expect("a parser of the table")
}

fn reached(episodes: &[Episode], parser: usize, is_fresh: bool) -> usize {
    episodes
        .iter()
        .filter(|episode| {
            let (whole, fresh) = episode.reached[parser];
            if is_fresh { fresh } else { whole }.is_some()
        })
        .count()
}

#[test]
fn fresh_tails_read_sooner_after_every_resize_and_never_otherwise_than_the_app() {
    let table = experiment();
    print(&table);
    for (class, episodes) in &table {
        for (index, parser) in PARSERS.iter().enumerate() {
            let missing = unreached(episodes, index);
            if !missing.is_empty() {
                println!("{class}: {} never read after {missing:?}", parser.name);
            }
            assert!(reached(episodes, index, true) >= reached(episodes, index, false));
        }
    }
    let boxed = &table["recorded, box redrawn"];
    for name in ["mode", "images", "dialog", "menu", "ultracode", "fast"] {
        assert_eq!(reached(boxed, parser(name), false), 0, "{name}");
    }
    for name in ["images", "dialog", "ultracode", "fast"] {
        assert_eq!(reached(boxed, parser(name), true), boxed.len(), "{name}");
    }
    // The mock's rounded box has no rule for its footer to hang from.
    assert_eq!(reached(boxed, parser("mode"), true), 0);
    // Every screen but the model dialog has a rule in what Ink redraws; the model dialog is read
    // once what is above its title is redrawn too. Narrowed, the auto mode's footer takes a row
    // more than Ink erased, written without erasing the rest of it: what xterm holds there is not
    // known.
    let ink = &table["transcribed, Ink redraw"];
    let (dialogs, others): (Vec<&Episode>, Vec<&Episode>) = ink
        .iter()
        .partition(|episode| episode.label.starts_with("model dialog"));
    for name in ["mode", "dialog", "ultracode", "fast"] {
        let missing: Vec<&str> = others
            .iter()
            .filter(|episode| episode.reached[parser(name)].1.is_none())
            .map(|episode| episode.label.as_str())
            .collect();
        assert_eq!(missing, ["mode auto: 80x24 to 60x20, resized"], "{name}");
    }
    let missing: Vec<&str> = dialogs
        .iter()
        .filter(|episode| episode.reached[parser("menu")].1.is_none())
        .map(|episode| episode.label.as_str())
        .collect();
    assert_eq!(missing, ["model dialog newer: 80x24 to 120x40, resized"]);
    assert_eq!(reached(ink, parser("mode"), false), 14);
    let redrawn = &table["recorded, all redrawn"];
    for index in 0..PARSERS.len() {
        assert_eq!(reached(redrawn, index, false), redrawn.len());
    }
}
