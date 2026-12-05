//! `run`: one command to completion, within a time limit.

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use super::capture::HeadTail;
use super::command::{Priority, shell_command, spawn_shell};
use super::jobs::JobSignal;
use super::processes::Processes;
use super::recording::Started;
use crate::ledger::Kind;

/// How long output may keep arriving after the shell exits (from what it left running).
const AFTER_EXIT: Duration = Duration::from_secs(2);
/// Between asking a timed-out command to stop and forcing it.
const STOP_GRACE: Duration = Duration::from_secs(2);

pub(crate) struct RunRequest {
    pub(crate) script: String,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) stdin: Option<String>,
    pub(crate) timeout: Duration,
    pub(crate) priority: Priority,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Exit {
    Code(i32),
    /// Unix only; Windows reports every ending as an exit code.
    #[cfg_attr(windows, allow(dead_code))]
    Signal(i32),
    TimedOut,
}

pub(crate) struct RunOutcome {
    pub(crate) exit: Exit,
    pub(crate) stdout: HeadTail,
    pub(crate) stderr: HeadTail,
    pub(crate) elapsed: Duration,
}

type Sink = Arc<Mutex<HeadTail>>;

pub(crate) async fn run(request: RunRequest, processes: &Processes) -> io::Result<RunOutcome> {
    let started = Instant::now();
    let mut command = shell_command(&request.script, request.priority);
    command
        .current_dir(&request.cwd)
        .envs(request.env)
        .stdin(if request.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = spawn_shell(&mut command, request.priority)?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the command exited before it started"))?;
    let tracked = processes.track(
        pid,
        Started {
            kind: Kind::Run,
            id: None,
            command: String::new(),
            cwd: request.cwd.clone(),
            output: None,
        },
    );

    if let (Some(text), Some(mut pipe)) = (request.stdin, child.stdin.take()) {
        tokio::spawn(async move {
            let _ = pipe.write_all(text.as_bytes()).await;
        });
    }
    let stdout: Sink = Arc::default();
    let stderr: Sink = Arc::default();
    let mut readers = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        readers.push(tokio::spawn(collect(pipe, Arc::clone(&stdout))));
    }
    if let Some(pipe) = child.stderr.take() {
        readers.push(tokio::spawn(collect(pipe, Arc::clone(&stderr))));
    }

    let exit = match tokio::time::timeout(request.timeout, child.wait()).await {
        Ok(status) => {
            let status = status?;
            let _ = tokio::time::timeout(AFTER_EXIT, futures_join(readers)).await;
            let exit = exit_of(status);
            tracked.keep(Some(&exit));
            exit
        }
        Err(_) => {
            processes.signal(pid, JobSignal::Terminate);
            let _ = tokio::time::timeout(STOP_GRACE, child.wait()).await;
            // Also ends what ignored the request and what moved out of the group.
            processes.signal(pid, JobSignal::Kill);
            let _ = child.wait().await;
            tracked.release();
            Exit::TimedOut
        }
    };
    Ok(RunOutcome {
        exit,
        stdout: take(&stdout),
        stderr: take(&stderr),
        elapsed: started.elapsed(),
    })
}

async fn collect(mut pipe: impl AsyncRead + Unpin, sink: Sink) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(count) = pipe.read(&mut buffer).await {
        if count == 0 {
            return;
        }
        sink.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(&buffer[..count]);
    }
}

async fn futures_join(readers: Vec<tokio::task::JoinHandle<()>>) {
    for reader in readers {
        let _ = reader.await;
    }
}

fn take(sink: &Sink) -> HeadTail {
    std::mem::take(&mut *sink.lock().unwrap_or_else(PoisonError::into_inner))
}

fn exit_of(status: std::process::ExitStatus) -> Exit {
    if let Some(code) = status.code() {
        return Exit::Code(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Exit::Signal(signal);
        }
    }
    Exit::Code(-1)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn request(script: &str, timeout: Duration) -> RunRequest {
        RunRequest {
            script: script.to_owned(),
            cwd: std::env::temp_dir(),
            env: vec![("CM_TEST_VALUE".into(), "seven".into())],
            stdin: None,
            timeout,
            priority: Priority::Normal,
        }
    }

    #[allow(clippy::unwrap_used)]
    async fn niceness(priority: Priority) -> i32 {
        let mut request = request("ps -o nice= -p $$", Duration::from_secs(10));
        request.priority = priority;
        let outcome = run(request, &Processes::default()).await.unwrap();
        assert_eq!(outcome.exit, Exit::Code(0));
        outcome.stdout.render(100).trim().parse().unwrap()
    }

    #[tokio::test]
    async fn runs_low_priority_commands_niced() {
        let normal = niceness(Priority::Normal).await;
        assert_eq!(niceness(Priority::Low).await, (normal + 10).min(20));
    }

    #[tokio::test]
    async fn stops_a_low_priority_command_with_its_children_too() {
        let marker = tempfile::tempdir().unwrap();
        let file = marker.path().join("late");
        let script = format!("(sleep 1; touch '{}') & sleep 30", file.display());
        let mut request = request(&script, Duration::from_millis(300));
        request.priority = Priority::Low;
        let outcome = run(request, &Processes::default()).await.unwrap();
        assert_eq!(outcome.exit, Exit::TimedOut);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!file.exists(), "the background child kept running");
    }

    #[tokio::test]
    async fn collects_both_streams_and_the_exit_code() {
        let outcome = run(
            request(
                "echo out; echo \"$CM_TEST_VALUE\" >&2; exit 3",
                Duration::from_secs(10),
            ),
            &Processes::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.exit, Exit::Code(3));
        assert_eq!(outcome.stdout.render(100), "out\n");
        assert_eq!(outcome.stderr.render(100), "seven\n");
    }

    #[tokio::test]
    async fn feeds_stdin_and_runs_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let mut request = request("cat; pwd", Duration::from_secs(10));
        request.stdin = Some("piped ".into());
        request.cwd = folder.path().to_owned();
        let outcome = run(request, &Processes::default()).await.unwrap();
        let text = outcome.stdout.render(1000);
        assert!(text.starts_with("piped "), "{text}");
        let canonical = folder.path().canonicalize().unwrap();
        assert!(
            text.trim_end().ends_with(canonical.to_str().unwrap()),
            "{text}"
        );
    }

    #[tokio::test]
    async fn stops_a_command_that_runs_too_long_with_its_children() {
        let marker = tempfile::tempdir().unwrap();
        let file = marker.path().join("late");
        let script = format!("(sleep 3; touch '{}') & sleep 30", file.display());
        let started = Instant::now();
        let outcome = run(
            request(&script, Duration::from_millis(300)),
            &Processes::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.exit, Exit::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!file.exists(), "the background child kept running");
    }

    #[tokio::test]
    async fn returns_when_the_shell_exits_although_a_child_holds_the_output() {
        let processes = Processes::default();
        let started = Instant::now();
        let outcome = run(
            request("echo ready; sleep 30 &", Duration::from_secs(20)),
            &processes,
        )
        .await
        .unwrap();
        assert_eq!(outcome.exit, Exit::Code(0));
        assert!(started.elapsed() < Duration::from_secs(5));
        processes.stop_all();
    }
}
