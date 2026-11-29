//! A short conversation in JSON lines with a program (Codex's `app-server`, Claude Code's
//! stream-json input), here or in an account's Linux, to ask it something such as its models.
//! Bounded in time and in what it prints; the program ends when the conversation does.
//! Nothing it prints is logged.

use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::lines::Lines;
use super::linux::Process;
use crate::runtime::{SessionInput, SessionOutput};

/// Most read from a program in one conversation.
const MAX_OUTPUT: usize = 16 * 1024 * 1024;

/// What to do after hearing a line.
pub(super) enum Heard<T> {
    Wait,
    Send(Vec<Value>),
    Done(T),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    TimedOut,
    /// It ended, or printed too much, before answering.
    Ended,
}

/// Sends `first`, then hands each JSON line the program prints to `hear` until it has its
/// answer or `limit` passes. Lines that are not JSON are skipped. The program ends when
/// `process` is dropped, on return.
pub(super) async fn converse<T>(
    mut process: Process,
    first: Vec<Value>,
    limit: Duration,
    mut hear: impl FnMut(&Value) -> Heard<T>,
) -> Result<T, Failure> {
    let deadline = Instant::now() + limit;
    send(&process.input, first).await?;
    let mut lines = Lines::default();
    let mut read = 0usize;
    loop {
        let output = tokio::time::timeout_at(deadline, process.output.recv())
            .await
            .map_err(|_| Failure::TimedOut)?;
        let bytes = match output {
            Some(SessionOutput::Stdout(bytes)) => bytes,
            Some(SessionOutput::Stderr(_) | SessionOutput::Clipboard(_)) => continue,
            Some(SessionOutput::Exit(_)) | None => return Err(Failure::Ended),
        };
        read = read.saturating_add(bytes.len());
        if read > MAX_OUTPUT {
            return Err(Failure::Ended);
        }
        let mut heard = Vec::new();
        lines.push(&bytes, |line| {
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                heard.push(value);
            }
        });
        for value in heard {
            match hear(&value) {
                Heard::Wait => {}
                Heard::Send(messages) => send(&process.input, messages).await?,
                Heard::Done(answer) => return Ok(answer),
            }
        }
    }
}

async fn send(input: &mpsc::Sender<SessionInput>, messages: Vec<Value>) -> Result<(), Failure> {
    for message in messages {
        let mut line = message.to_string();
        line.push('\n');
        input
            .send(SessionInput::Data(Bytes::from(line)))
            .await
            .map_err(|_| Failure::Ended)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;

    fn process() -> (
        Process,
        mpsc::Receiver<SessionInput>,
        mpsc::Sender<SessionOutput>,
    ) {
        let (input, inputs) = mpsc::channel(8);
        let (outputs, output) = mpsc::channel(8);
        let process = Process {
            input,
            output,
            ending: None,
            terminate: CancellationToken::new(),
            _keep: Box::new(()),
        };
        (process, inputs, outputs)
    }

    #[tokio::test]
    async fn answers_come_in_pieces_and_garbage_is_skipped() {
        let (process, mut inputs, outputs) = process();
        tokio::spawn(async move {
            let Some(SessionInput::Data(asked)) = inputs.recv().await else {
                panic!("asked nothing");
            };
            assert_eq!(&asked[..], b"{\"ask\":1}\n");
            for part in [&b"Loading...\n{\"answ"[..], b"er\":42}\n"] {
                outputs
                    .send(SessionOutput::Stdout(Bytes::from_static(part)))
                    .await
                    .unwrap();
            }
            let _keep = inputs;
            std::future::pending::<()>().await;
        });
        let answer = converse(
            process,
            vec![json!({"ask": 1})],
            Duration::from_secs(5),
            |line| {
                line.get("answer")
                    .and_then(Value::as_u64)
                    .map_or(Heard::Wait, Heard::Done)
            },
        )
        .await;
        assert_eq!(answer, Ok(42));
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_never_answers_runs_out_of_time() {
        let (process, _inputs, _outputs) = process();
        let answer = converse::<()>(process, Vec::new(), Duration::from_secs(15), |_| {
            Heard::Wait
        })
        .await;
        assert_eq!(answer, Err(Failure::TimedOut));
    }

    #[tokio::test]
    async fn a_program_that_ends_first_did_not_answer() {
        let (process, _inputs, outputs) = process();
        outputs
            .send(SessionOutput::Exit(cm_proto::ExitStatus::Code(1)))
            .await
            .unwrap();
        let answer =
            converse::<()>(process, Vec::new(), Duration::from_secs(5), |_| Heard::Wait).await;
        assert_eq!(answer, Err(Failure::Ended));
    }
}
