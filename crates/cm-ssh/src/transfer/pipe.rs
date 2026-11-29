//! Driving remote processes for transfers: feeding their input from a channel, collecting
//! their output, and turning a failed command into an error with its first stderr line.

use bytes::Bytes;
use tokio::sync::mpsc;

use crate::error::Error;
use crate::exec::HeadTail;
use crate::process::{Exit, Process, ProcessEvent, ProcessInput};
use crate::transfer::Shell;

/// Stderr kept for error messages.
const STDERR_KEPT: usize = 4096;

/// Sends `prefix`, then every chunk from `chunks` to the process, then ends its input.
pub(crate) async fn feed(
    input: &ProcessInput,
    prefix: Bytes,
    mut chunks: mpsc::Receiver<Bytes>,
) -> Result<(), Error> {
    if !prefix.is_empty() {
        input.write(prefix).await?;
    }
    while let Some(chunk) = chunks.recv().await {
        input.write(chunk).await?;
    }
    input.eof().await
}

/// Waits for the process to end. Stdout goes to `sink` when given (and is otherwise
/// collected up to `max_stdout`); a non-zero exit becomes [`Error::Remote`].
pub(crate) async fn finish(
    output: &mut mpsc::Receiver<ProcessEvent>,
    sink: Option<&mpsc::Sender<Bytes>>,
    max_stdout: usize,
) -> Result<Vec<u8>, Error> {
    let mut stdout = Vec::new();
    let mut stderr = HeadTail::new(STDERR_KEPT);
    let mut exit = Exit::Unknown;
    while let Some(event) = output.recv().await {
        match event {
            ProcessEvent::Stdout(data) => match sink {
                Some(sink) => {
                    if sink.send(data).await.is_err() {
                        return Err(Error::Io(std::io::Error::other(
                            "the local side stopped reading",
                        )));
                    }
                }
                None => {
                    if stdout.len() + data.len() > max_stdout {
                        return Err(Error::remote("the command printed more than expected"));
                    }
                    stdout.extend_from_slice(&data);
                }
            },
            ProcessEvent::Stderr(data) => stderr.push(&data),
            ProcessEvent::Exit(code) => exit = code,
        }
    }
    let (stderr, _) = stderr.finish();
    match exit {
        Exit::Code(0) => Ok(stdout),
        other => Err(command_failed(&other, &stderr)),
    }
}

pub(crate) fn command_failed(exit: &Exit, stderr: &[u8]) -> Error {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let line: String = line.chars().filter(|c| !c.is_control()).take(300).collect();
    let status = match exit {
        Exit::Code(code) => format!("exit code {code}"),
        Exit::Signal(signal) => format!("signal {signal}"),
        Exit::Unknown => "no exit status".to_owned(),
    };
    if line.is_empty() {
        Error::remote(status)
    } else {
        Error::remote(format!("{line} ({status})"))
    }
}

/// Starts `command`, retrying a few times when the server refuses the channel (its session
/// limit is still counting processes that just ended).
pub(crate) async fn spawn(shell: &dyn Shell, command: &str) -> Result<Process, Error> {
    let mut delay = std::time::Duration::from_millis(100);
    for _ in 0..4 {
        match shell.spawn(command).await {
            Err(Error::Channel { .. }) => {
                tokio::time::sleep(delay).await;
                delay *= 3;
            }
            other => return other,
        }
    }
    shell.spawn(command).await
}

/// Runs `command` with `stdin` and returns its stdout (at most `max_stdout` bytes).
pub(crate) async fn run(
    shell: &dyn Shell,
    command: &str,
    stdin: Bytes,
    max_stdout: usize,
) -> Result<Vec<u8>, Error> {
    let Process { input, mut output } = spawn(shell, command).await?;
    let send = async {
        if !stdin.is_empty() {
            input.write(stdin).await?;
        }
        input.eof().await
    };
    let (sent, result) = tokio::join!(send, finish(&mut output, None, max_stdout));
    let stdout = result?;
    // The command may succeed without reading all of its input.
    if let Err(error) = sent {
        tracing::debug!(%error, "command input not fully sent");
    }
    Ok(stdout)
}
