//! `--progress`: what a command is doing while it does it, for a program to show as it happens.
//! Each event is one JSON object on a line of standard error: a step starts or ends, a tool writes
//! a line, a compiler finds a problem at a place in the plugin (docs/plugins.md lists the fields).
//! The report printed at the end does not change.

mod diagnostic;
mod sources;

use std::io::{self, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde::Serialize;

use crate::report::{Outcome, Report, Severity};

pub use diagnostic::{Compiler, Diagnostic, Parser, Place};
pub use sources::Sources;

/// The version of the events' shape, in their `progress` field.
pub const FORMAT: u32 = 1;
/// The most characters of text one event carries.
pub const MAX_TEXT: usize = 2000;

/// What a command does, in this order; each at most once, and one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Check,
    Fetch,
    Build,
    /// Zipping: the store package, or the source.
    Pack,
}

/// Where events go: nowhere, unless `--progress` asked for them.
#[derive(Clone, Default)]
pub struct Progress {
    sink: Option<Arc<Sink>>,
}

struct Sink {
    out: Mutex<Box<dyn Write + Send>>,
    /// The step running now, which the lines of tools belong to.
    step: Mutex<Option<Step>>,
}

/// A step that started; [`Progress::end`] ends it.
#[must_use]
#[derive(Debug)]
pub struct Started {
    step: Step,
    at: Instant,
}

#[derive(Serialize)]
struct Envelope<'a> {
    progress: u32,
    step: Step,
    #[serde(flatten)]
    event: Event<'a>,
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Event<'a> {
    Start,
    End {
        ok: bool,
        ms: u64,
    },
    Line {
        text: &'a str,
    },
    Diagnostic {
        severity: Severity,
        message: &'a str,
        #[serde(flatten)]
        place: Option<&'a Place>,
    },
}

impl Progress {
    /// Events on standard error.
    pub fn stderr() -> Self {
        Self::to(Box::new(io::stderr()))
    }

    pub(crate) fn to(out: Box<dyn Write + Send>) -> Self {
        Self {
            sink: Some(Arc::new(Sink {
                out: Mutex::new(out),
                step: Mutex::new(None),
            })),
        }
    }

    pub fn is_on(&self) -> bool {
        self.sink.is_some()
    }

    pub fn start(&self, step: Step) -> Started {
        if let Some(sink) = &self.sink {
            *lock(&sink.step) = Some(step);
        }
        self.emit(step, Event::Start);
        Started {
            step,
            at: Instant::now(),
        }
    }

    /// Ends a step, which went well when its work did and nothing in the report stops the command.
    pub fn end(&self, started: Started, done: bool, report: &Report) {
        if let Some(sink) = &self.sink {
            *lock(&sink.step) = None;
        }
        let ms = u64::try_from(started.at.elapsed().as_millis()).unwrap_or(u64::MAX);
        let ok = done && report.outcome() == Outcome::Ok;
        self.emit(started.step, Event::End { ok, ms });
    }

    /// Runs `work` as `step`; `done` tells from what it returned whether it did its work.
    pub fn step<T>(
        &self,
        step: Step,
        report: &mut Report,
        work: impl FnOnce(&mut Report) -> T,
        done: impl FnOnce(&T) -> bool,
    ) -> T {
        let started = self.start(step);
        let result = work(report);
        self.end(started, done(&result), report);
        result
    }

    /// The lines of one stream of a tool that starts now, as events of the running step.
    pub fn lines(&self, parser: Option<Parser>) -> Option<Lines> {
        let step = (*lock(&self.sink.as_ref()?.step))?;
        Some(Lines {
            progress: self.clone(),
            step,
            parser,
        })
    }

    fn emit(&self, step: Step, event: Event<'_>) {
        let Some(sink) = &self.sink else {
            return;
        };
        let envelope = Envelope {
            progress: FORMAT,
            step,
            event,
        };
        let Ok(mut line) = serde_json::to_string(&envelope) else {
            return;
        };
        line.push('\n');
        // Whoever reads the events may have gone; the command still finishes and reports.
        let mut out = lock(&sink.out);
        let _ = out.write_all(line.as_bytes());
        let _ = out.flush();
    }
}

impl std::fmt::Debug for Progress {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Progress")
            .field("on", &self.is_on())
            .finish()
    }
}

/// The lines of one stream of a tool, as events of the step it runs in.
pub struct Lines {
    progress: Progress,
    step: Step,
    parser: Option<Parser>,
}

impl Lines {
    /// One line as the tool wrote it, with its line break.
    pub fn take(&mut self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end_matches(['\n', '\r']);
        self.progress
            .emit(self.step, Event::Line { text: &clean(text) });
        let Some(found) = self.parser.as_mut().and_then(|parser| parser.feed(text)) else {
            return;
        };
        self.progress.emit(
            self.step,
            Event::Diagnostic {
                severity: found.severity,
                message: &clean(&found.message),
                place: found.place.as_ref(),
            },
        );
    }
}

/// `text` without control characters but tabs, cut to [`MAX_TEXT`] characters.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|character| *character == '\t' || !character.is_control())
        .take(MAX_TEXT)
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Events written to memory, for tests.
#[cfg(test)]
pub(crate) fn captured() -> (Progress, Arc<Mutex<Vec<u8>>>) {
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let written = Arc::new(Mutex::new(Vec::new()));
    (Progress::to(Box::new(Shared(written.clone()))), written)
}

/// The events written so far, one string per line.
#[cfg(test)]
pub(crate) fn events(written: &Mutex<Vec<u8>>) -> Vec<String> {
    String::from_utf8(lock(written).clone())
        .expect("UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::report::Finding;

    fn report() -> Report {
        Report::new("build", PathBuf::from("/p"))
    }

    #[test]
    fn steps_start_and_end_with_whether_they_went_well() {
        let (progress, written) = captured();
        let mut report = report();
        let checked = progress.step(Step::Check, &mut report, |_| true, |done| *done);
        assert!(checked);
        progress.step(
            Step::Build,
            &mut report,
            |report| report.fail_plugin(Finding::error("build_failed"), None),
            |_| true,
        );
        let events: Vec<serde_json::Value> = events(&written)
            .iter()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .collect();
        let shape: Vec<(String, String, Option<bool>)> = events
            .iter()
            .map(|event| {
                (
                    event["step"].as_str().expect("step").to_owned(),
                    event["event"].as_str().expect("event").to_owned(),
                    event["ok"].as_bool(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("check".to_owned(), "start".to_owned(), None),
                ("check".to_owned(), "end".to_owned(), Some(true)),
                ("build".to_owned(), "start".to_owned(), None),
                ("build".to_owned(), "end".to_owned(), Some(false)),
            ]
        );
        assert!(events.iter().all(|event| event["progress"] == 1));
        assert!(events[1]["ms"].is_u64(), "{}", events[1]);
    }

    #[test]
    fn events_have_a_fixed_shape() {
        let (progress, written) = captured();
        let started = progress.start(Step::Fetch);
        let mut lines = progress.lines(None).expect("a step runs");
        lines.take(b"  Downloaded serde v1.0.228\r\n");
        progress.end(started, false, &report());
        progress.emit(
            Step::Build,
            Event::Diagnostic {
                severity: Severity::Error,
                message: "mismatched types",
                place: Some(&Place {
                    file: "src/lib.rs".to_owned(),
                    line: 12,
                    column: 5,
                }),
            },
        );
        progress.emit(
            Step::Build,
            Event::Diagnostic {
                severity: Severity::Warning,
                message: "unused import",
                place: None,
            },
        );
        let mut events = events(&written);
        let end = events.remove(2);
        assert!(
            end.starts_with(r#"{"progress":1,"step":"fetch","event":"end","ok":false,"ms":"#),
            "{end}"
        );
        assert_eq!(
            events,
            [
                r#"{"progress":1,"step":"fetch","event":"start"}"#,
                r#"{"progress":1,"step":"fetch","event":"line","text":"  Downloaded serde v1.0.228"}"#,
                r#"{"progress":1,"step":"build","event":"diagnostic","severity":"error","message":"mismatched types","file":"src/lib.rs","line":12,"column":5}"#,
                r#"{"progress":1,"step":"build","event":"diagnostic","severity":"warning","message":"unused import"}"#,
            ]
        );
    }

    #[test]
    fn lines_belong_to_the_running_step_only() {
        let (progress, written) = captured();
        assert!(progress.lines(None).is_none());
        let started = progress.start(Step::Build);
        assert!(progress.lines(None).is_some());
        progress.end(started, true, &report());
        assert!(progress.lines(None).is_none());
        assert!(Progress::default().lines(None).is_none());
        assert_eq!(events(&written).len(), 2);
    }

    #[test]
    fn text_loses_control_characters_and_is_cut() {
        assert_eq!(clean("a\tb\u{1b}[31mc\u{7f}\u{85}d\u{0}"), "a\tb[31mcd");
        let long = "界".repeat(MAX_TEXT + 5);
        let cut = clean(&long);
        assert_eq!(cut.chars().count(), MAX_TEXT);
        assert_eq!(clean("e\u{301} \u{202e}"), "e\u{301} \u{202e}");
    }

    #[test]
    fn nothing_is_written_when_progress_is_off() {
        let progress = Progress::default();
        assert!(!progress.is_on());
        let started = progress.start(Step::Pack);
        progress.end(started, true, &report());
    }
}
