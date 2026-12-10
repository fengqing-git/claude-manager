//! Sessions without a terminal: separate stdout and stderr, end of input passed through, and
//! signals forwarded to the program's process group.

use std::os::unix::process::CommandExt as _;
use std::process::Stdio;

use bytes::BytesMut;
use cm_proto::{ApiError, ExitStatus};
use nix::sys::signal::Signal as HostSignal;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::command::PreparedCommand;
use super::{CHUNK_SIZE, DRAIN_GRACE, STOP_GRACE, SessionEnds, process};
use crate::children::ChildRegistry;
use crate::errors::{Chain, internal};
use crate::runtime::{SessionInput, SessionOutput};

pub(super) fn spawn(
    command: PreparedCommand,
    children: &ChildRegistry,
    ends: SessionEnds,
) -> Result<(), ApiError> {
    let SessionEnds {
        input: input_queue,
        output: output_queue,
        terminate,
        ended,
    } = ends;
    match command.program {
        Err(reason) => {
            tokio::spawn(process::report_unrunnable(
                reason,
                command.name,
                output_queue,
                false,
            ));
        }
        Ok(program) => {
            let mut host = std::process::Command::new(program);
            host.arg0(&command.name)
                .args(&command.args)
                .current_dir(&command.cwd)
                .env_clear()
                .envs(command.env)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .process_group(0);
            let child = cm_platform::spawn_child(&mut Command::from(host))
                .map_err(|error| internal("could not start a session", &error))?;
            tokio::spawn(supervise(
                child,
                input_queue,
                output_queue,
                terminate,
                children.clone(),
                ended,
            ));
        }
    }
    Ok(())
}

async fn supervise(
    mut child: Child,
    input: mpsc::Receiver<SessionInput>,
    output: mpsc::Sender<SessionOutput>,
    terminate: CancellationToken,
    children: ChildRegistry,
    ended: DropGuard,
) {
    let Some(pid) = child.id() else {
        let _ = output
            .send(SessionOutput::Exit(ExitStatus::Code(255)))
            .await;
        return;
    };
    children.record(pid);
    let mut orphan = process::OrphanGuard::new(pid);
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(copy(
            stdout,
            output.clone(),
            SessionOutput::Stdout,
        )));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(copy(
            stderr,
            output.clone(),
            SessionOutput::Stderr,
        )));
    }
    let writer = tokio::spawn(feed(child.stdin.take(), input, pid));

    let status = tokio::select! {
        status = child.wait() => status,
        () = terminate.cancelled() => {
            process::signal_group(pid, HostSignal::SIGHUP);
            match tokio::time::timeout(STOP_GRACE, child.wait()).await {
                Ok(status) => status,
                Err(_) => {
                    process::signal_group(pid, HostSignal::SIGKILL);
                    child.wait().await
                }
            }
        }
    };
    orphan.collected();
    drop(ended);
    writer.abort();
    // Output written just before exiting must arrive before the exit status; descendants that
    // keep the pipes open are not waited for beyond a short grace period.
    let _ = tokio::time::timeout(DRAIN_GRACE, futures::future::join_all(readers)).await;
    children.forget(pid);
    let exit = match status {
        Ok(status) => process::from_std(status),
        Err(error) => {
            tracing::warn!(pid, error = %Chain(&error), "could not wait for a session");
            ExitStatus::Code(255)
        }
    };
    let _ = output.send(SessionOutput::Exit(exit)).await;
}

async fn copy(
    mut source: impl AsyncRead + Unpin,
    output: mpsc::Sender<SessionOutput>,
    wrap: fn(bytes::Bytes) -> SessionOutput,
) {
    loop {
        let mut buffer = BytesMut::with_capacity(CHUNK_SIZE);
        match source.read_buf(&mut buffer).await {
            Ok(0) => break,
            Ok(_) => {
                if output.send(wrap(buffer.freeze())).await.is_err() {
                    break;
                }
            }
            Err(error) => {
                tracing::debug!(error = %Chain(&error), "session output closed");
                break;
            }
        }
    }
}

async fn feed(mut stdin: Option<ChildStdin>, mut input: mpsc::Receiver<SessionInput>, pid: u32) {
    while let Some(message) = input.recv().await {
        match message {
            SessionInput::Data(bytes) => {
                let Some(pipe) = stdin.as_mut() else {
                    continue;
                };
                if let Err(error) = pipe.write_all(&bytes).await {
                    // The program stopped reading its input.
                    tracing::debug!(error = %Chain(&error), "session input closed");
                    stdin = None;
                }
            }
            SessionInput::PasteImage { completed, .. } => {
                let _ = completed.send(Err(ApiError::invalid_request(
                    "images need a real Claude terminal",
                )));
            }
            // Dropping the pipe is how the program sees end of input.
            SessionInput::Eof => stdin = None,
            SessionInput::Signal(signal) => {
                if let Some(signal) = process::host_signal(signal) {
                    process::signal_group(pid, signal);
                }
            }
            SessionInput::Resize(_) => {}
        }
    }
}
