//! Running a project's check command and keeping the end of what it printed.

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::{ExitStatus, MAX_CHECK_OUTPUT_BYTES, Signal, TeamCheckOutcome};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::runtime::{SessionInput, SessionOutput};
use crate::team::board::Wish;
use crate::team::linux::Process;

const TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// How long a killed command may take to report its end.
const EXIT_GRACE: Duration = Duration::from_secs(10);

/// How a check went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Ran {
    pub(in crate::team) outcome: TeamCheckOutcome,
    pub(in crate::team) exit_code: Option<i32>,
    /// The end of its output, as plain text.
    pub(in crate::team) output: String,
}

impl Ran {
    pub(super) fn did_not_run(why: &str) -> Self {
        Self {
            outcome: TeamCheckOutcome::DidNotRun,
            exit_code: None,
            output: why.to_owned(),
        }
    }
}

/// Follows the command until it ends, runs out of `limit`, or the task is told to stop.
pub(super) async fn follow(
    mut process: Process,
    limit: Duration,
    wish: &mut watch::Receiver<Wish>,
) -> Ran {
    let mut tail = Tail::default();
    let deadline = Instant::now() + limit;
    let mut stopped: Option<Wish> = None;
    let mut is_timed_out = false;
    let mut escalate_at: Option<Instant> = None;
    let mut give_up_at: Option<Instant> = None;
    let mut is_wish_gone = false;
    let mut exit = None;
    loop {
        tokio::select! {
            output = process.output.recv() => match output {
                Some(SessionOutput::Stdout(bytes) | SessionOutput::Stderr(bytes)) => tail.push(&bytes),
                Some(SessionOutput::Clipboard(_)) => {}
                Some(SessionOutput::Exit(status)) => {
                    exit = Some(status);
                    break;
                }
                None => break,
            },
            changed = wish.changed(), if !is_wish_gone && stopped.is_none() => {
                let wished = match changed {
                    Ok(()) => *wish.borrow_and_update(),
                    Err(_) => {
                        is_wish_gone = true;
                        Wish::Cancel
                    }
                };
                if wished != Wish::Run {
                    stopped = Some(wished);
                    terminate(&process, &mut escalate_at);
                }
            }
            () = tokio::time::sleep_until(deadline), if !is_timed_out && stopped.is_none() => {
                is_timed_out = true;
                terminate(&process, &mut escalate_at);
            }
            () = until(escalate_at) => {
                let _ = process.input.try_send(SessionInput::Signal(Signal::Kill));
                process.terminate.cancel();
                escalate_at = None;
                give_up_at = Some(Instant::now() + EXIT_GRACE);
            }
            () = until(give_up_at) => break,
        }
    }
    let output = tail.text();
    if let Some(wished) = stopped {
        let why = match wished {
            Wish::Cancel => "it stopped: the task was cancelled",
            Wish::Pause => "it stopped: the task was paused",
            Wish::Shutdown => "it stopped: Claude Manager is stopping",
            Wish::Run => "it stopped",
        };
        return Ran::did_not_run(why);
    }
    let exit_code = exit.map(ExitStatus::shell_code);
    let outcome = match (is_timed_out, exit) {
        (true, _) => TeamCheckOutcome::TimedOut,
        (false, Some(ExitStatus::Code(0))) => TeamCheckOutcome::Passed,
        (false, Some(_)) => TeamCheckOutcome::Failed,
        (false, None) => {
            return Ran {
                outcome: TeamCheckOutcome::DidNotRun,
                exit_code: None,
                output: join(&output, "it ended without an exit code"),
            };
        }
    };
    Ran {
        outcome,
        exit_code,
        output,
    }
}

fn join(output: &str, why: &str) -> String {
    if output.is_empty() {
        why.to_owned()
    } else {
        format!("{output}\n{why}")
    }
}

fn terminate(process: &Process, escalate_at: &mut Option<Instant>) {
    let _ = process.input.try_send(SessionInput::Signal(Signal::Term));
    escalate_at.get_or_insert(Instant::now() + TERMINATE_GRACE);
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The last bytes of the output, at most twice the kept size while it runs.
#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
}

impl Tail {
    fn push(&mut self, chunk: &[u8]) {
        self.bytes.extend(chunk);
        let room = 2 * MAX_CHECK_OUTPUT_BYTES;
        if self.bytes.len() > room {
            self.bytes.drain(..self.bytes.len() - room);
        }
    }

    fn text(&self) -> String {
        let bytes: Vec<u8> = self.bytes.iter().copied().collect();
        tail(
            &plain(&String::from_utf8_lossy(&bytes)),
            MAX_CHECK_OUTPUT_BYTES,
        )
    }
}

/// Text without terminal escapes or other control characters, line breaks kept.
pub(super) fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => match characters.next() {
                // CSI: parameters, then one final byte.
                Some('[') => {
                    for next in characters.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                // OSC and the like: up to BEL or ST.
                Some(']' | 'P' | '_' | '^') => {
                    while let Some(next) = characters.next() {
                        if next == '\u{7}' {
                            break;
                        }
                        if next == '\u{1b}' && characters.peek() == Some(&'\\') {
                            characters.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if characters.peek() == Some(&'\n') => {}
            '\r' => plain.push('\n'),
            '\n' | '\t' => plain.push(character),
            _ if character.is_control() => {}
            _ => plain.push(character),
        }
    }
    plain
}

/// The end of `text`, at most `max` bytes, starting at a line when it can.
pub(super) fn tail(text: &str, max: usize) -> String {
    let text = text.trim_end();
    if text.len() <= max {
        return text.trim_start_matches('\n').to_owned();
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let cut = &text[start..];
    match cut.find('\n') {
        Some(line) if line + 1 < cut.len() => cut[line + 1..].to_owned(),
        _ => cut.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_loses_its_escapes_and_keeps_its_lines() {
        assert_eq!(
            plain(
                "\u{1b}[1;31merror\u{1b}[0m: x\r\n\u{1b}]8;;http://a\u{7}link\u{1b}]8;;\u{7}\rnext\u{7}"
            ),
            "error: x\nlink\nnext"
        );
    }

    #[test]
    fn the_tail_starts_at_a_line() {
        let text = "first line\nsecond line\nthird";
        assert_eq!(tail(text, 100), text);
        assert_eq!(tail(text, 14), "third");
        assert_eq!(tail("é".repeat(10).as_str(), 5), "éé");
    }
}
