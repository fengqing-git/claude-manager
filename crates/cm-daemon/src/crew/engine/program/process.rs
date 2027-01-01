//! A worker's program on this computer while it runs: what it prints, and ending it. An end it
//! was asked for escalates by itself: after a grace it is killed with everything it started,
//! and after another it is taken for gone.

use std::time::Duration;

use bytes::Bytes;
use cm_chat::codex::without_address;
use cm_proto::{ExitStatus, Signal, TeamJobItem, TeamOutputStream};
use tokio::time::Instant;

use crate::runtime::{SessionInput, SessionOutput};
use crate::team::lines::Lines;
use crate::team::linux::Process;
use crate::team::live::bound;

/// How long an interrupted program may take to end before it is killed.
pub(in crate::crew::engine) const INTERRUPT_GRACE: Duration = Duration::from_secs(15);
const TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// How long a killed program may take to report its end.
const EXIT_GRACE: Duration = Duration::from_secs(10);
/// How much of what it wrote to stderr is kept, only to tell why it ended.
const MAX_STDERR: usize = 4096;

pub(in crate::crew::engine) enum Heard {
    Stdout(Bytes),
    /// Lines it wrote to stderr, for the transcript.
    Stderr(Vec<TeamJobItem>),
    /// `None`: it could not be followed to its end.
    Ended(Option<ExitStatus>),
}

pub(in crate::crew::engine) struct Program {
    process: Process,
    stderr: Vec<u8>,
    stderr_lines: Lines,
    kill_at: Option<Instant>,
    give_up_at: Option<Instant>,
}

impl Program {
    pub(in crate::crew::engine) fn new(process: Process) -> Self {
        Self {
            process,
            stderr: Vec::new(),
            stderr_lines: Lines::default(),
            kill_at: None,
            give_up_at: None,
        }
    }

    pub(in crate::crew::engine) async fn write(&mut self, text: impl Into<Bytes>) {
        let _ = self
            .process
            .input
            .send(SessionInput::Data(text.into()))
            .await;
    }

    /// Nothing more goes in.
    pub(in crate::crew::engine) async fn close_input(&mut self) {
        let _ = self.process.input.send(SessionInput::Eof).await;
    }

    /// Asks it to end, and kills it unless it does within `grace`.
    pub(in crate::crew::engine) fn signal(&mut self, signal: Signal, grace: Duration) {
        let _ = self.process.input.try_send(SessionInput::Signal(signal));
        let at = Instant::now() + grace;
        self.kill_at = Some(self.kill_at.map_or(at, |earlier| earlier.min(at)));
    }

    /// Kills it unless it ended by itself within `grace`.
    pub(in crate::crew::engine) fn expect_end(&mut self, grace: Duration) {
        let at = Instant::now() + grace;
        self.kill_at = Some(self.kill_at.map_or(at, |earlier| earlier.min(at)));
    }

    pub(in crate::crew::engine) async fn next(&mut self) -> Heard {
        loop {
            tokio::select! {
                output = self.process.output.recv() => match output {
                    Some(SessionOutput::Stdout(bytes)) => return Heard::Stdout(bytes),
                    Some(SessionOutput::Stderr(bytes)) => {
                        let room = MAX_STDERR.saturating_sub(self.stderr.len());
                        self.stderr.extend_from_slice(&bytes[..bytes.len().min(room)]);
                        let mut lines = Vec::new();
                        self.stderr_lines
                            .push(&bytes, |line| lines.push(stderr_item(line)));
                        return Heard::Stderr(lines);
                    }
                    Some(SessionOutput::Clipboard(_)) => {}
                    Some(SessionOutput::Exit(status)) => return Heard::Ended(Some(status)),
                    None => return Heard::Ended(None),
                },
                () = until(self.kill_at) => {
                    let _ = self
                        .process
                        .input
                        .try_send(SessionInput::Signal(Signal::Kill));
                    self.process.terminate.cancel();
                    self.kill_at = None;
                    self.give_up_at = Some(Instant::now() + EXIT_GRACE);
                }
                () = until(self.give_up_at) => return Heard::Ended(None),
            }
        }
    }

    /// Ends it and everything it started.
    pub(in crate::crew::engine) async fn end(mut self) {
        self.signal(Signal::Term, TERMINATE_GRACE);
        while !matches!(self.next().await, Heard::Ended(_)) {}
    }

    /// What it wrote to stderr, from the start.
    pub(in crate::crew::engine) fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }

    /// The last line of stderr, when no line break followed it.
    pub(in crate::crew::engine) fn rest_of_stderr(&mut self) -> Option<TeamJobItem> {
        let rest = self.stderr_lines.take_rest();
        (!rest.is_empty()).then(|| stderr_item(&rest))
    }
}

fn stderr_item(line: &[u8]) -> TeamJobItem {
    let line = without_address(&String::from_utf8_lossy(line));
    TeamJobItem::Output {
        stream: TeamOutputStream::Stderr,
        text: bound::output(&line, bound::MAX_LINE),
    }
}

pub(in crate::crew::engine) async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// A program's exit in words.
pub(in crate::crew::engine) fn status_words(status: Option<ExitStatus>) -> String {
    match status {
        Some(ExitStatus::Code(code)) => format!("exit code {code}"),
        Some(status) => format!("signal, exit code {}", status.shell_code()),
        None => "no exit code".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_of_its_errors_does_not_name_the_service_it_asked() {
        let line = b"ERROR: no answer, url: http://127.0.0.1:8123/made-up/v1/responses";
        assert_eq!(
            stderr_item(line),
            TeamJobItem::Output {
                stream: TeamOutputStream::Stderr,
                text: "ERROR: no answer".into(),
            }
        );
    }
}
