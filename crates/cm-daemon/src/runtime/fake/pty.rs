//! Sessions with a terminal. portable-pty does blocking I/O, so each session uses one thread
//! for output, one for input, and a blocking task waiting for the program to exit.

use std::io::{Read, Write};

use bytes::Bytes;
use cm_proto::{ApiError, ExitStatus, TtyRequest, TtySize};
use nix::errno::Errno;
use nix::sys::signal::Signal as HostSignal;
use nix::sys::wait::{WaitStatus, waitpid};
use nix::unistd::Pid;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::command::PreparedCommand;
use super::{CHUNK_SIZE, DRAIN_GRACE, STOP_GRACE, SessionEnds, process};
use crate::children::ChildRegistry;
use crate::errors::Chain;
use crate::runtime::{SessionInput, SessionOutput};

/// What a terminal sends for end of input (Ctrl-D).
const END_OF_TRANSMISSION: u8 = 0x04;

pub(super) fn spawn(
    command: PreparedCommand,
    tty: &TtyRequest,
    children: &ChildRegistry,
    ends: SessionEnds,
) -> Result<(), ApiError> {
    let SessionEnds {
        input: input_queue,
        output: output_queue,
        terminate,
        ended,
    } = ends;
    let program = match command.program {
        Ok(program) => program,
        Err(reason) => {
            tokio::spawn(process::report_unrunnable(
                reason,
                command.name,
                output_queue,
                true,
            ));
            return Ok(());
        }
    };

    let pair = native_pty_system()
        .openpty(pty_size(TtySize {
            cols: tty.cols,
            rows: tty.rows,
        }))
        .map_err(|error| failure("could not open a terminal", error))?;
    let mut builder = CommandBuilder::new(program);
    builder.args(&command.args);
    builder.cwd(&command.cwd);
    builder.env_clear();
    for (key, value) in &command.env {
        builder.env(key, value);
    }
    let child = pair
        .slave
        .spawn_command(builder)
        .map_err(|error| failure("could not start a session", error))?;
    // Our copy of the terminal's other end must close, or its output never ends.
    drop(pair.slave);
    let pid = child
        .process_id()
        .ok_or_else(|| ApiError::internal("a started session has no process id"))?;
    // Exit statuses are collected with waitpid below, which reports signals precisely.
    drop(child);
    let orphan = process::OrphanGuard::new(pid);
    children.record(pid);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| failure("could not read from a terminal", error))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| failure("could not write to a terminal", error))?;
    let (output_done, output_finished) = oneshot::channel();
    let output_for_reader = output_queue.clone();
    spawn_thread("cm-pty-output", move || {
        read_output(reader, &output_for_reader);
        let _ = output_done.send(());
    })?;
    let master = pair.master;
    spawn_thread("cm-pty-input", move || {
        write_input(writer, master, input_queue)
    })?;
    tokio::spawn(supervise(
        pid,
        output_queue,
        output_finished,
        terminate,
        children.clone(),
        orphan,
        ended,
    ));
    Ok(())
}

async fn supervise(
    pid: u32,
    output: mpsc::Sender<SessionOutput>,
    output_finished: oneshot::Receiver<()>,
    terminate: CancellationToken,
    children: ChildRegistry,
    mut orphan: process::OrphanGuard,
    ended: DropGuard,
) {
    let mut waiting = tokio::task::spawn_blocking(move || wait_for_exit(pid));
    let status = tokio::select! {
        status = &mut waiting => status,
        () = terminate.cancelled() => {
            // Like closing a terminal window.
            process::signal_group(pid, HostSignal::SIGHUP);
            match tokio::time::timeout(STOP_GRACE, &mut waiting).await {
                Ok(status) => status,
                Err(_) => {
                    process::signal_group(pid, HostSignal::SIGKILL);
                    waiting.await
                }
            }
        }
    };
    orphan.collected();
    drop(ended);
    let _ = tokio::time::timeout(DRAIN_GRACE, output_finished).await;
    children.forget(pid);
    let exit = match status {
        Ok(Ok(status)) => process::from_wait(status),
        Ok(Err(error)) => {
            tracing::warn!(pid, error = %Chain(&error), "could not wait for a session");
            ExitStatus::Code(255)
        }
        Err(error) => {
            tracing::warn!(pid, error = %Chain(&error), "the session waiter failed");
            ExitStatus::Code(255)
        }
    };
    let _ = output.send(SessionOutput::Exit(exit)).await;
}

fn wait_for_exit(pid: u32) -> nix::Result<WaitStatus> {
    // Process ids fit in an i32 on macOS.
    let pid = Pid::from_raw(pid as i32);
    loop {
        match waitpid(pid, None) {
            Err(Errno::EINTR) => continue,
            other => return other,
        }
    }
}

fn read_output(mut reader: Box<dyn Read + Send>, output: &mpsc::Sender<SessionOutput>) {
    let mut buffer = vec![0; CHUNK_SIZE];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(len) => {
                let chunk = Bytes::copy_from_slice(&buffer[..len]);
                if output.blocking_send(SessionOutput::Stdout(chunk)).is_err() {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            // macOS reports EIO once the last program using the terminal has exited.
            Err(error) => {
                tracing::debug!(error = %Chain(&error), "terminal output closed");
                break;
            }
        }
    }
}

fn write_input(
    mut writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    mut input: mpsc::Receiver<SessionInput>,
) {
    while let Some(message) = input.blocking_recv() {
        let result = match message {
            SessionInput::Data(bytes) => writer.write_all(&bytes).and_then(|()| writer.flush()),
            SessionInput::Eof => writer
                .write_all(&[END_OF_TRANSMISSION])
                .and_then(|()| writer.flush()),
            SessionInput::Resize(size) => {
                if let Err(error) = master.resize(pty_size(size)) {
                    tracing::debug!(error = %error, "could not resize a terminal");
                }
                Ok(())
            }
            // With a terminal, Ctrl-C and friends arrive as input bytes instead.
            SessionInput::Signal(_) => Ok(()),
            SessionInput::PasteImage { completed, .. } => {
                let _ = completed.send(Err(cm_proto::ApiError::invalid_request(
                    "images need a real Claude terminal",
                )));
                Ok(())
            }
        };
        if let Err(error) = result {
            tracing::debug!(error = %Chain(&error), "terminal input closed");
            break;
        }
    }
}

fn pty_size(size: TtySize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn spawn_thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), ApiError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(drop)
        .map_err(|error| crate::errors::internal("could not start a session thread", &error))
}

fn failure(context: &str, error: anyhow::Error) -> ApiError {
    let error: Box<dyn std::error::Error + Send + Sync> = error.into();
    crate::errors::internal(context, error.as_ref())
}
