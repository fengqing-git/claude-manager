//! One background review: the main account's conversation resumed without a window
//! (`claude -p --resume <conversation>`, Claude Code's public flags) with the batch as its
//! prompt on stdin, followed until the turn ends, and what it cost.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ExitStatus, Signal, TeamJobItem, TeamNotification};
use serde_json::Value;
use tokio::sync::watch;
use tokio::time::Instant;

use super::host::Host;
use crate::runtime::{SessionInput, SessionOutput};
use crate::team::cause;
use crate::team::lines::Lines;
use crate::team::live::claude;
use crate::team::note::Note;
use crate::team::stream;

/// Longest a review may take, like a task's default.
pub(super) const RUN_LIMIT: Duration = Duration::from_secs(60 * 60);
/// How long an interrupted review may take to end before it is killed.
const INTERRUPT_GRACE: Duration = Duration::from_secs(15);
const TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// How long a killed program may take to report its end.
const EXIT_GRACE: Duration = Duration::from_secs(10);
const MAX_STDERR: usize = 4096;
const MAX_WHY_CHARS: usize = 300;

/// What a review is handed.
#[derive(Debug, Clone)]
pub(super) struct Batch {
    pub(super) leader: InstanceId,
    pub(super) leader_name: String,
    pub(super) conversation: String,
    /// The conversation's folder on this computer, where Claude Code finds it.
    pub(super) folder: PathBuf,
    /// The news it carries, oldest first.
    pub(super) notes: Vec<TeamNotification>,
    pub(super) message: String,
}

impl Batch {
    pub(super) fn jobs(&self) -> Vec<String> {
        jobs_of(&self.notes)
    }
}

/// The tasks the news is of, each once, in order.
pub(super) fn jobs_of(notes: &[TeamNotification]) -> Vec<String> {
    let mut jobs: Vec<String> = Vec::new();
    for note in notes {
        if !jobs.contains(&note.job) {
            jobs.push(note.job.clone());
        }
    }
    jobs
}

/// Why a review stops before its turn ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// The person opened the conversation: it is theirs now.
    Handover,
    /// Claude Manager is stopping.
    Shutdown,
    /// The conversation is being deleted.
    Ended,
}

/// What a review cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Usage {
    pub(super) took: Duration,
    pub(super) input_tokens: Option<u64>,
    pub(super) output_tokens: Option<u64>,
}

/// Why a review failed, in terms of the main account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Why {
    /// Claude Code in the main account does not have the conversation.
    NoConversation,
    DidNotStart(String),
    SignedOut,
    UsageLimit(Option<String>),
    AccountStopped,
    TimedOut,
    Reported(String),
    Exited {
        code: i32,
        reason: Option<String>,
    },
}

impl Why {
    pub(super) fn text(&self, leader: &str) -> String {
        match self {
            Self::NoConversation => {
                format!("{leader}'s Claude Code no longer has this conversation.")
            }
            Self::DidNotStart(problem) => {
                format!("Claude Code did not start in {leader}: {problem}")
            }
            Self::SignedOut => format!("{leader}'s Claude Code is not signed in."),
            Self::UsageLimit(Some(reset)) => {
                format!("{leader} reached its Claude usage limit, which resets {reset}.")
            }
            Self::UsageLimit(None) => format!("{leader} reached its Claude usage limit."),
            Self::AccountStopped => format!("{leader}'s sandbox stopped during the review."),
            Self::TimedOut => "The review took longer than an hour.".to_owned(),
            Self::Reported(line) => format!("Claude Code reported an error: {line}"),
            Self::Exited {
                code,
                reason: Some(reason),
            } => format!("Claude Code ended without finishing (exit code {code}): {reason}"),
            Self::Exited { code, reason: None } => {
                format!("Claude Code ended without finishing (exit code {code}).")
            }
        }
    }
}

/// How a review ended. `is_taken`: Claude Code had resumed the conversation with the
/// message, so the news is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ended {
    Reviewed(Usage),
    Failed {
        why: Why,
        is_taken: bool,
        usage: Usage,
    },
    Stopped {
        why: Stop,
        is_taken: bool,
    },
}

pub(super) fn arguments(conversation: &str) -> Vec<String> {
    [
        "-p",
        "--resume",
        conversation,
        "--output-format",
        "stream-json",
        "--verbose",
        // Nobody is there to answer a permission prompt; its Linux is the boundary, as for
        // a helper's task.
        "--permission-mode",
        "bypassPermissions",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// What the output said so far.
#[derive(Default)]
struct Seen {
    is_taken: bool,
    result: Option<Finished>,
    stderr: Vec<u8>,
    stop: Option<Stop>,
    is_timed_out: bool,
    is_account_stopped: bool,
    exit: Option<ExitStatus>,
}

struct Finished {
    text: String,
    is_error: bool,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

/// Runs the review; `taken` is called once Claude Code resumed the conversation with the
/// message.
pub(super) async fn review(
    host: &Arc<dyn Host>,
    batch: &Batch,
    stop: &mut watch::Receiver<Option<Stop>>,
    taken: impl AsyncFnOnce(),
) -> Ended {
    let started = Instant::now();
    let opened = host.resume(
        batch.leader,
        arguments(&batch.conversation),
        batch.folder.clone(),
        format!("team-review:{}", batch.conversation),
    );
    let mut process = tokio::select! {
        opened = opened => match opened {
            Ok(process) => process,
            Err(problem) => {
                return Ended::Failed {
                    why: Why::DidNotStart(stream::clean(&problem, MAX_WHY_CHARS)),
                    is_taken: false,
                    usage: Usage { took: started.elapsed(), ..Usage::default() },
                };
            }
        },
        why = stopped(stop) => return Ended::Stopped { why, is_taken: false },
    };
    // `-p` reads its prompt from stdin until it ends.
    let message = bytes::Bytes::from(batch.message.clone().into_bytes());
    let _ = process.input.send(SessionInput::Data(message)).await;
    let _ = process.input.send(SessionInput::Eof).await;

    let mut seen = Seen::default();
    let mut taken = Some(taken);
    let mut lines = Lines::default();
    let mut ending = process.ending.take();
    let deadline = started + RUN_LIMIT;
    let mut escalate_at: Option<Instant> = None;
    let mut give_up_at: Option<Instant> = None;
    loop {
        tokio::select! {
            output = process.output.recv() => match output {
                Some(SessionOutput::Stdout(bytes)) => {
                    let mut said = Vec::new();
                    lines.push(&bytes, |line| said.extend(read(line)));
                    for value in said {
                        if hear(&value, &batch.conversation, &mut seen)
                            && let Some(taken) = taken.take()
                        {
                            taken().await;
                        }
                    }
                }
                Some(SessionOutput::Stderr(bytes)) => {
                    let room = MAX_STDERR.saturating_sub(seen.stderr.len());
                    seen.stderr.extend_from_slice(&bytes[..bytes.len().min(room)]);
                }
                Some(SessionOutput::Clipboard(_)) => {}
                Some(SessionOutput::Exit(status)) => {
                    seen.exit = Some(status);
                    break;
                }
                None => break,
            },
            why = stopped(stop), if seen.stop.is_none() => {
                seen.stop = Some(why);
                // As Esc does: the turn stops where it is and the conversation keeps it.
                let _ = process.input.try_send(SessionInput::Signal(Signal::Int));
                escalate_at.get_or_insert(Instant::now() + INTERRUPT_GRACE);
            }
            () = tokio::time::sleep_until(deadline), if !seen.is_timed_out && seen.stop.is_none() => {
                seen.is_timed_out = true;
                let _ = process.input.try_send(SessionInput::Signal(Signal::Term));
                escalate_at = Some(Instant::now() + TERMINATE_GRACE);
            }
            () = until(escalate_at) => {
                let _ = process.input.try_send(SessionInput::Signal(Signal::Kill));
                process.terminate.cancel();
                escalate_at = None;
                give_up_at = Some(Instant::now() + EXIT_GRACE);
            }
            () = until(give_up_at) => break,
            stopped = until_ending(&mut ending), if !seen.is_account_stopped => {
                if stopped {
                    seen.is_account_stopped = true;
                }
                ending = None;
            }
        }
    }
    // The account stopping and the program ending arrive together; either may come first.
    if let Some(mut receiver) = ending
        && receiver.try_recv().is_ok()
    {
        seen.is_account_stopped = true;
    }
    let rest = lines.take_rest();
    if let Some(value) = read(&rest) {
        hear(&value, &batch.conversation, &mut seen);
    }
    decide(seen, started.elapsed(), &batch.leader_name)
}

fn read(line: &[u8]) -> Option<Value> {
    serde_json::from_slice(line).ok()
}

/// Notes what a line says; true when it shows Claude Code took the conversation and message.
fn hear(value: &Value, conversation: &str, seen: &mut Seen) -> bool {
    match value.get("type").and_then(Value::as_str) {
        Some("system") if value.get("subtype").and_then(Value::as_str) == Some("init") => {
            let session = value.get("session_id").and_then(Value::as_str);
            if session.is_some_and(|session| !session.eq_ignore_ascii_case(conversation)) {
                tracing::warn!("a background review went on in another conversation than asked");
            }
            let is_new = !seen.is_taken;
            seen.is_taken = true;
            is_new
        }
        Some("result") => {
            if let Some(TeamJobItem::Finished {
                is_error,
                text,
                input_tokens,
                output_tokens,
                ..
            }) = claude::items(value).into_iter().next()
            {
                seen.result = Some(Finished {
                    text,
                    is_error,
                    input_tokens,
                    output_tokens,
                });
            }
            false
        }
        _ => false,
    }
}

async fn stopped(stop: &mut watch::Receiver<Option<Stop>>) -> Stop {
    loop {
        if let Some(why) = *stop.borrow_and_update() {
            return why;
        }
        if stop.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// True when the account stopped under the program; false when nobody can say any more.
async fn until_ending(
    ending: &mut Option<tokio::sync::oneshot::Receiver<cm_proto::NoticeCode>>,
) -> bool {
    match ending {
        Some(receiver) => receiver.await.is_ok(),
        None => std::future::pending().await,
    }
}

fn decide(seen: Seen, took: Duration, leader: &str) -> Ended {
    let Seen {
        is_taken,
        result,
        stderr,
        stop,
        is_timed_out,
        is_account_stopped,
        exit,
    } = seen;
    let usage = Usage {
        took,
        input_tokens: result.as_ref().and_then(|result| result.input_tokens),
        output_tokens: result.as_ref().and_then(|result| result.output_tokens),
    };
    let failed = |why| Ended::Failed {
        why,
        is_taken,
        usage,
    };
    if let Some(why) = stop {
        return Ended::Stopped { why, is_taken };
    }
    if is_timed_out {
        return failed(Why::TimedOut);
    }
    let stderr = String::from_utf8_lossy(&stderr);
    // Claude Code 2.1 says so on stderr, with an error result that has no words.
    if !is_taken && stderr.to_lowercase().contains("no conversation found") {
        return failed(Why::NoConversation);
    }
    match result {
        // A one-line "success" that is really a sign-in or limit message is a failure.
        Some(Finished {
            text,
            is_error: false,
            ..
        }) => match limit_or_sign_in(leader, &text).filter(|_| is_one_short_line(&text)) {
            Some(why) => failed(why),
            None => Ended::Reviewed(usage),
        },
        Some(Finished {
            text,
            is_error: true,
            ..
        }) if !text.trim().is_empty() => {
            failed(limit_or_sign_in(leader, &text).unwrap_or_else(|| {
                Why::Reported(stream::clean(
                    text.lines().next().unwrap_or_default(),
                    MAX_WHY_CHARS,
                ))
            }))
        }
        _ if is_account_stopped => failed(Why::AccountStopped),
        _ => failed(
            limit_or_sign_in(leader, &stderr).unwrap_or_else(|| Why::Exited {
                code: exit.map_or(-1, ExitStatus::shell_code),
                reason: cause::reason(&stderr),
            }),
        ),
    }
}

fn is_one_short_line(text: &str) -> bool {
    text.lines().count() <= 1 && text.chars().count() <= MAX_WHY_CHARS
}

fn limit_or_sign_in(leader: &str, said: &str) -> Option<Why> {
    match cause::of_claude(leader, said)? {
        Note::SignedOut { .. } => Some(Why::SignedOut),
        Note::UsageLimit { reset, .. } => Some(Why::UsageLimit(reset)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen() -> Seen {
        Seen::default()
    }

    #[test]
    fn a_resume_that_finds_no_conversation_says_so() {
        let mut lost = seen();
        lost.stderr = b"No conversation found with session ID: 0b5c\n".to_vec();
        lost.exit = Some(ExitStatus::Code(1));
        assert_eq!(
            decide(lost, Duration::from_secs(2), "Main"),
            Ended::Failed {
                why: Why::NoConversation,
                is_taken: false,
                usage: Usage {
                    took: Duration::from_secs(2),
                    ..Usage::default()
                },
            }
        );
    }

    #[test]
    fn a_missing_conversation_is_told_apart_from_its_wordless_error_result() {
        // What Claude Code 2.1.327 prints for `-p --resume` of a conversation it lacks.
        let mut lost = seen();
        hear(
            &serde_json::json!({"type": "result", "subtype": "error_during_execution",
                "is_error": true, "num_turns": 0, "session_id": "c",
                "usage": {"input_tokens": 0, "output_tokens": 0}}),
            "c",
            &mut lost,
        );
        lost.stderr = b"No conversation found with session ID: c".to_vec();
        lost.exit = Some(ExitStatus::Code(1));
        assert!(matches!(
            decide(lost, Duration::ZERO, "Main"),
            Ended::Failed {
                why: Why::NoConversation,
                is_taken: false,
                ..
            }
        ));
        let mut wordless = seen();
        wordless.is_taken = true;
        wordless.result = Some(Finished {
            text: String::new(),
            is_error: true,
            input_tokens: None,
            output_tokens: None,
        });
        wordless.stderr = b"Error: socket hang up\n".to_vec();
        wordless.exit = Some(ExitStatus::Code(1));
        assert!(matches!(
            decide(wordless, Duration::ZERO, "Main"),
            Ended::Failed {
                why: Why::Exited { code: 1, reason: Some(reason) },
                ..
            } if reason == "Error: socket hang up"
        ));
    }

    #[test]
    fn a_turn_that_ends_counts_what_it_cost() {
        let mut done = seen();
        done.is_taken = true;
        let result = serde_json::json!({"type": "result", "is_error": false,
            "result": "Accepted t1.", "duration_ms": 5000,
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 7}});
        assert!(!hear(&result, "c", &mut done));
        assert_eq!(
            decide(done, Duration::from_secs(6), "Main"),
            Ended::Reviewed(Usage {
                took: Duration::from_secs(6),
                input_tokens: Some(100),
                output_tokens: Some(7),
            })
        );
    }

    #[test]
    fn a_limit_message_is_not_a_review() {
        let mut limited = seen();
        limited.is_taken = true;
        limited.result = Some(Finished {
            text: "You've hit your limit · resets 3pm (Asia/Taipei)".to_owned(),
            is_error: false,
            input_tokens: None,
            output_tokens: None,
        });
        assert!(matches!(
            decide(limited, Duration::ZERO, "Main"),
            Ended::Failed {
                why: Why::UsageLimit(Some(_)),
                is_taken: true,
                ..
            }
        ));
    }

    #[test]
    fn only_the_first_init_counts_as_taking_the_message() {
        let mut once = seen();
        let init = serde_json::json!({"type": "system", "subtype": "init", "session_id": "c"});
        assert!(hear(&init, "C", &mut once));
        assert!(!hear(&init, "C", &mut once));
    }

    #[test]
    fn a_stop_wins_over_what_the_output_said() {
        let mut stopped = seen();
        stopped.is_taken = true;
        stopped.stop = Some(Stop::Handover);
        stopped.exit = Some(ExitStatus::Code(130));
        assert_eq!(
            decide(stopped, Duration::ZERO, "Main"),
            Ended::Stopped {
                why: Stop::Handover,
                is_taken: true
            }
        );
    }

    #[test]
    fn the_arguments_resume_the_conversation_in_print_mode() {
        let args = arguments("0b5c7d2e-2222-4a5b-9c3d-000000000009");
        assert_eq!(
            args[..3],
            ["-p", "--resume", "0b5c7d2e-2222-4a5b-9c3d-000000000009"]
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--output-format", "stream-json"])
        );
        assert!(!args.iter().any(|arg| arg == "--fork-session"));
    }
}
