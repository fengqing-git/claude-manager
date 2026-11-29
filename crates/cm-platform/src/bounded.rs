//! Running a helper program with a time limit and capped output, so that a hung or chatty
//! program can never stall or flood the caller.
#![allow(unsafe_code)]

use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use nix::sys::signal::{Signal, killpg};
#[cfg(unix)]
use nix::unistd::{Pid, setsid};
use thiserror::Error;

use crate::child::spawn_std_child;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long output may keep arriving after the program exits. Background processes it
/// started can hold the pipes open forever; whatever arrived by then is kept.
const DRAIN_GRACE: Duration = Duration::from_millis(200);
const CHUNK_SIZE: usize = 8 * 1024;

/// What a finished program printed. Each stream holds at most the requested number of bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("could not start {}", program.display())]
    Start {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} did not finish within {} ms", program.display(), timeout.as_millis())]
    TimedOut { program: PathBuf, timeout: Duration },
    #[error("could not wait for {}", program.display())]
    Wait {
        program: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Runs `command` in a session of its own, with stdin on `/dev/null`. Output beyond
/// `max_output` bytes per stream is dropped. Its whole process group is killed once it exits
/// or `timeout` passes, so nothing it started in the background outlives it. Blocking.
pub(crate) fn run_bounded(
    mut command: Command,
    timeout: Duration,
    max_output: usize,
) -> Result<CommandOutput, CommandError> {
    let program = PathBuf::from(command.get_program());
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Without a controlling terminal, an interactive shell started from one never stops itself
    // trying to take it over. The new session also makes the child lead its own process group.
    // SAFETY: the closure runs in the child between fork and exec and only calls setsid, which
    // is async-signal-safe.
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| setsid().map(drop).map_err(io::Error::from));
    }
    let mut child = spawn_std_child(&mut command).map_err(|source| CommandError::Start {
        program: program.clone(),
        source,
    })?;
    let stdout = Collector::start(child.stdout.take(), max_output);
    let stderr = Collector::start(child.stderr.take(), max_output);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                kill_group(&mut child);
                break status;
            }
            Ok(None) if Instant::now() >= deadline => {
                kill_group(&mut child);
                return Err(CommandError::TimedOut { program, timeout });
            }
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(source) => {
                kill_group(&mut child);
                return Err(CommandError::Wait { program, source });
            }
        }
    };
    let drain_until = Instant::now() + DRAIN_GRACE;
    Ok(CommandOutput {
        status,
        stdout: stdout.finish(drain_until),
        stderr: stderr.finish(drain_until),
    })
}

fn kill_group(child: &mut Child) {
    // The child leads its own session and group, so its pid is the group id.
    #[cfg(windows)]
    crate::windows::jobs::terminate(child.id());
    #[cfg(windows)]
    let _ = child.kill();
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
    }
    let _ = child.wait();
}

/// Reads one stream on a thread of its own, keeping at most `limit` bytes.
struct Collector {
    buffer: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<()>,
}

impl Collector {
    fn start(stream: Option<impl Into<Source>>, limit: usize) -> Self {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let (finished, done) = mpsc::channel();
        if let Some(stream) = stream {
            let mut source: Source = stream.into();
            let sink = Arc::clone(&buffer);
            let spawned = thread::Builder::new()
                .name("cm-output".to_owned())
                .spawn(move || {
                    let mut chunk = [0u8; CHUNK_SIZE];
                    loop {
                        match source.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(len) => {
                                let mut kept = lock(&sink);
                                let room = limit.saturating_sub(kept.len());
                                kept.extend_from_slice(&chunk[..len.min(room)]);
                            }
                            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                    let _ = finished.send(());
                });
            if let Err(error) = spawned {
                tracing::warn!(%error, "could not start a thread to read a program's output");
            }
        }
        Self { buffer, done }
    }

    /// The bytes read so far, after waiting until `deadline` for the stream to end.
    fn finish(self, deadline: Instant) -> Vec<u8> {
        let _ = self
            .done
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *lock(&self.buffer))
    }
}

/// Either output stream of a child.
enum Source {
    Stdout(ChildStdout),
    Stderr(ChildStderr),
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stdout(stream) => stream.read(buf),
            Self::Stderr(stream) => stream.read(buf),
        }
    }
}

impl From<ChildStdout> for Source {
    fn from(stream: ChildStdout) -> Self {
        Self::Stdout(stream)
    }
}

impl From<ChildStderr> for Source {
    fn from(stream: ChildStderr) -> Self {
        Self::Stderr(stream)
    }
}

fn lock(buffer: &Mutex<Vec<u8>>) -> std::sync::MutexGuard<'_, Vec<u8>> {
    // A reader thread only appends; the bytes stay usable even if it panicked.
    buffer.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn collects_both_streams_and_the_status() {
        let output = run_bounded(
            shell("echo out; echo err >&2; exit 3"),
            Duration::from_secs(5),
            1024,
        )
        .unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(output.stdout, b"out\n");
        assert_eq!(output.stderr, b"err\n");
    }

    #[test]
    fn caps_the_output() {
        let output =
            run_bounded(shell("yes | head -c 100000"), Duration::from_secs(5), 1000).unwrap();
        assert_eq!(output.stdout.len(), 1000);
    }

    #[test]
    fn kills_programs_that_take_too_long() {
        let started = Instant::now();
        let error = run_bounded(shell("sleep 30"), Duration::from_millis(200), 1024).unwrap_err();
        assert!(matches!(error, CommandError::TimedOut { .. }), "{error:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn background_processes_holding_the_pipe_do_not_stall_the_caller() {
        let started = Instant::now();
        let output =
            run_bounded(shell("sleep 3 & echo done"), Duration::from_secs(5), 1024).unwrap();
        assert_eq!(output.stdout, b"done\n");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn reports_programs_that_cannot_start() {
        let error = run_bounded(
            Command::new("/nonexistent/program"),
            Duration::from_secs(1),
            1024,
        )
        .unwrap_err();
        assert!(matches!(error, CommandError::Start { .. }));
    }
}
