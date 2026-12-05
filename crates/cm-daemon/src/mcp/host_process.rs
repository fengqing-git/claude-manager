//! A server's program on this computer, started for one connection from an account. On a
//! Mac it leads a process group of its own, so whatever it starts ends with it; on Windows
//! the job every child is put in does the same. Stderr is drained without logging contents,
//! except a masked tail of Claude Manager's own built-in browser server.

use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::task::JoinHandle;

use super::pipe::StderrSummary;
use super::stderr_tail::StderrTail;
use crate::children::ChildRegistry;

/// How long a program whose input ended may take to exit before it is stopped.
const EXIT_GRACE: Duration = Duration::from_secs(5);
#[cfg_attr(windows, allow(dead_code))]
const TERM_GRACE: Duration = Duration::from_secs(2);
/// Claude Manager's `host` server stops what it started when asked to end (it gives that
/// 2 s, then forces it); it gets longer than that before it is forced itself.
#[cfg_attr(windows, allow(dead_code))]
const HOST_CONTROL_GRACE: Duration = Duration::from_secs(8);
/// Largest stderr size reported in the log per program.
const MAX_STDERR: usize = 4096;

/// What to start, already resolved.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    /// The whole environment; values may be secrets.
    pub(crate) env: Vec<(String, String)>,
    pub(crate) cwd: PathBuf,
    /// The server, for the log.
    pub(crate) server: String,
    /// Claude Manager's `host` server, whose programs may leave our job on Windows to start
    /// applications that outlive the connection.
    pub(crate) is_host_control: bool,
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Launch")
            .field("program", &self.program)
            .field("cwd", &self.cwd)
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

pub(crate) struct HostProcess {
    child: Child,
    pid: Option<u32>,
    children: ChildRegistry,
    server: String,
    tail: Option<Tail>,
    #[cfg_attr(windows, allow(dead_code))]
    is_host_control: bool,
}

struct Tail {
    kept: Arc<Mutex<StderrTail>>,
    reader: JoinHandle<()>,
}

/// How a program is doing, for the log when its connection failed.
pub(crate) struct Diagnosis {
    status: Option<ExitStatus>,
    stderr: Option<String>,
}

impl Diagnosis {
    pub(crate) fn status_text(&self) -> String {
        self.status
            .map_or_else(|| "still running".to_owned(), |status| status.to_string())
    }

    pub(crate) fn stderr_text(&self) -> &str {
        self.stderr.as_deref().unwrap_or("nothing")
    }
}

impl HostProcess {
    /// Starts `launch` with piped stdin and stdout.
    pub(crate) fn start(
        launch: &Launch,
        children: &ChildRegistry,
    ) -> io::Result<(Self, ChildStdin, ChildStdout)> {
        Self::start_with(launch, children, false)
    }

    /// Like `start`, keeping the end of stderr for `diagnosis`. Only for programs Claude
    /// Manager ships: other servers' stderr may hold their users' secrets.
    pub(crate) fn start_keeping_stderr_tail(
        launch: &Launch,
        children: &ChildRegistry,
    ) -> io::Result<(Self, ChildStdin, ChildStdout)> {
        Self::start_with(launch, children, true)
    }

    fn start_with(
        launch: &Launch,
        children: &ChildRegistry,
        keeps_tail: bool,
    ) -> io::Result<(Self, ChildStdin, ChildStdout)> {
        let mut command = host_command(launch)?;
        command
            .env_clear()
            .envs(launch.env.iter().map(|(name, value)| (name, value)))
            .current_dir(&launch.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // `host` must not be killed outright on a Mac: see `Drop`.
            .kill_on_drop(!(cfg!(unix) && launch.is_host_control));
        #[cfg(unix)]
        command.process_group(0);
        let mut child = if launch.is_host_control {
            cm_platform::spawn_child_allowing_breakaway(&mut command)?
        } else {
            cm_platform::spawn_child(&mut command)?
        };
        let pid = child.id();
        if let Some(pid) = pid {
            children.record(pid);
        }
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the program's pipes are missing"));
        };
        let mut tail = None;
        if let Some(stderr) = child.stderr.take() {
            let server = launch.server.clone();
            let kept = keeps_tail.then(|| Arc::new(Mutex::new(StderrTail::default())));
            let recorder = kept.clone();
            let reader = tokio::spawn(async move {
                // Read to the end so the program never blocks on a full pipe.
                let mut stderr = stderr;
                let mut summary = StderrSummary::default();
                let mut chunk = [0; 4096];
                while let Ok(count) = stderr.read(&mut chunk).await {
                    if count == 0 {
                        break;
                    }
                    summary.record(count, MAX_STDERR);
                    if let Some(recorder) = &recorder {
                        recorder
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .record(&chunk[..count]);
                    }
                }
                if summary.bytes > 0 {
                    tracing::debug!(%server, stderr_bytes = summary.bytes, truncated = summary.truncated, "MCP server wrote to stderr");
                }
            });
            tail = kept.map(|kept| Tail { kept, reader });
        }
        tracing::debug!(server = %launch.server, ?pid, "started an MCP server on this computer");
        Ok((
            Self {
                child,
                pid,
                children: children.clone(),
                server: launch.server.clone(),
                tail,
                is_host_control: launch.is_host_control,
            },
            stdin,
            stdout,
        ))
    }

    /// Waits a moment for the program to exit by itself (its input has ended), then stops it
    /// and everything it started.
    pub(crate) async fn finish(mut self) {
        match tokio::time::timeout(EXIT_GRACE, self.child.wait()).await {
            Ok(Ok(status)) => {
                if status.success() {
                    tracing::debug!(server = %self.server, %status, "MCP server ended");
                } else if self.tail.is_some() {
                    let diagnosis = self.diagnosis().await;
                    tracing::warn!(server = %self.server, %status, stderr = %diagnosis.stderr_text(), "MCP server exited unsuccessfully");
                } else {
                    tracing::warn!(server = %self.server, %status, "MCP server exited unsuccessfully");
                }
            }
            _ => self.terminate().await,
        }
        // Drop stops what is left of the group.
    }

    /// Whether the program still runs and the end of its stderr, when it was started to keep
    /// one. A program that ended gets a moment for its last stderr to be read.
    pub(crate) async fn diagnosis(&mut self) -> Diagnosis {
        let status = self.child.try_wait().ok().flatten();
        let Some(tail) = &self.tail else {
            return Diagnosis {
                status,
                stderr: None,
            };
        };
        if status.is_some() {
            for _ in 0..10 {
                if tail.reader.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let stderr = tail
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .render();
        Diagnosis { status, stderr }
    }

    #[cfg(test)]
    pub(crate) async fn finish_verified(mut self) -> io::Result<()> {
        let status = tokio::time::timeout(EXIT_GRACE, self.child.wait())
            .await
            .map_err(io::Error::other)??;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the fixture process exited with {status}"
            )))
        }
    }

    /// Cancellation has no EOF grace period: stop the tree and reap its root now. `host` is
    /// asked first, so it can stop its commands, which run in groups of their own.
    pub(crate) async fn stop(mut self) {
        #[cfg(unix)]
        {
            if self.is_host_control {
                self.terminate().await;
                return;
            }
            self.signal_group(nix::sys::signal::Signal::SIGKILL);
        }
        let _ = self.child.kill().await;
    }

    /// Asks the whole group to end; what ignores it is killed on drop, `host` right here.
    #[cfg(unix)]
    async fn terminate(&mut self) {
        self.signal_group(nix::sys::signal::Signal::SIGTERM);
        let grace = if self.is_host_control {
            HOST_CONTROL_GRACE
        } else {
            TERM_GRACE
        };
        if tokio::time::timeout(grace, self.child.wait())
            .await
            .is_err()
        {
            tracing::debug!(server = %self.server, "MCP server ignored SIGTERM");
            if self.is_host_control {
                self.signal_group(nix::sys::signal::Signal::SIGKILL);
                let _ = self.child.kill().await;
            }
        }
    }

    /// The job object ends the whole tree when the program is killed on drop.
    #[cfg(windows)]
    async fn terminate(&mut self) {}

    #[cfg(unix)]
    fn signal_group(&self, signal: nix::sys::signal::Signal) {
        if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) {
            let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), signal);
        }
    }
}

fn host_command(launch: &Launch) -> io::Result<tokio::process::Command> {
    #[cfg(windows)]
    if launch.program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    }) {
        let path = cm_platform::without_verbatim_prefix(&launch.program);
        let program = path.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the batch program path is not Unicode",
            )
        })?;
        let line = super::command::windows_batch_line(program, &launch.args)
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let mut command = tokio::process::Command::new(cm_platform::command_prompt()?);
        command.args(["/e:on", "/v:off", "/d", "/s", "/c"]);
        command.raw_arg(line);
        return Ok(command);
    }
    let mut command = tokio::process::Command::new(&launch.program);
    command.args(&launch.args);
    Ok(command)
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        // `host` still running (the daemon is exiting) is only asked to end, which stops what
        // it started. Its record stays, so the next daemon ends it if need be.
        #[cfg(unix)]
        if self.is_host_control && matches!(self.child.try_wait(), Ok(None)) {
            self.signal_group(nix::sys::signal::Signal::SIGTERM);
            return;
        }
        #[cfg(unix)]
        self.signal_group(nix::sys::signal::Signal::SIGKILL);
        let _ = self.child.start_kill();
        if let Some(pid) = self.pid {
            self.children.forget(pid);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    fn launch(script: &str) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![
                ("PATH".into(), "/usr/bin:/bin".into()),
                ("GREETING".into(), "hello".into()),
            ],
            cwd: std::env::temp_dir(),
            server: "user:test".into(),
            is_host_control: false,
        }
    }

    #[tokio::test]
    async fn a_built_in_server_that_failed_reports_its_status_and_stderr_end() {
        let dir = tempfile::tempdir().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let (mut process, _stdin, _stdout) = HostProcess::start_keeping_stderr_tail(
            &launch("echo 'Managed Chrome DevTools could not start safely.' >&2; exit 3"),
            &registry,
        )
        .unwrap();
        let running = process.diagnosis().await;
        assert!(
            running.status.is_none()
                || running
                    .status
                    .is_some_and(|status| status.code() == Some(3))
        );
        while process.child.try_wait().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let ended = process.diagnosis().await;
        assert_eq!(ended.status.and_then(|status| status.code()), Some(3));
        assert_eq!(
            ended.stderr_text(),
            "Managed Chrome DevTools could not start safely."
        );
        let (mut other, _stdin, _stdout) =
            HostProcess::start(&launch("echo secret >&2; exit 1"), &registry).unwrap();
        while other.child.try_wait().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(other.diagnosis().await.stderr_text(), "nothing");
    }

    #[tokio::test]
    async fn runs_with_exactly_the_given_environment() {
        let dir = tempfile::tempdir().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let (process, mut stdin, mut stdout) = HostProcess::start(
            &launch("read line; echo \"$GREETING $line ${HOME:-nohome}\""),
            &registry,
        )
        .unwrap();
        stdin.write_all(b"world\n").await.unwrap();
        drop(stdin);
        let mut output = String::new();
        stdout.read_to_string(&mut output).await.unwrap();
        assert_eq!(output, "hello world nohome\n");
        process.finish().await;
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "the record is gone"
        );
    }

    #[tokio::test]
    async fn stopping_ends_everything_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let marker = dir.path().join("grandchild");
        let script = format!(
            "trap '' TERM; (trap '' TERM; sleep 30) & echo $! > '{}'; echo started; sleep 30",
            marker.display()
        );
        let (process, stdin, mut stdout) = HostProcess::start(&launch(&script), &registry).unwrap();
        let mut line = [0; 8];
        stdout.read_exact(&mut line).await.unwrap();
        let grandchild: i32 = std::fs::read_to_string(&marker)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        drop(stdin);
        tokio::time::timeout(Duration::from_secs(20), process.finish())
            .await
            .unwrap();
        let pid = nix::unistd::Pid::from_raw(grandchild);
        for _ in 0..100 {
            if nix::sys::signal::kill(pid, None).is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the grandchild outlived the server");
    }

    #[tokio::test]
    async fn cancellation_stops_a_stubborn_process_without_the_eof_grace_period() {
        let dir = tempfile::tempdir().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let (process, _stdin, mut stdout) = HostProcess::start(
            &launch("trap '' TERM; echo started; exec sleep 30"),
            &registry,
        )
        .unwrap();
        let mut line = [0; 8];
        stdout.read_exact(&mut line).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), process.stop())
            .await
            .expect("cancellation must not wait for EXIT_GRACE");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn the_host_server_is_asked_before_it_is_forced() {
        let dir = tempfile::tempdir().unwrap();
        let records = dir.path().join("records");
        std::fs::create_dir(&records).unwrap();
        let registry = ChildRegistry::new(records);
        for (name, is_dropped) in [("stopped", false), ("dropped", true)] {
            let marker = dir.path().join(name);
            // The line comes once the sleep has surely started, so the signal reaches it too.
            let script = format!(
                "trap 'echo asked > \"{}\"; exit 0' TERM; sleep 30 & sleep 0.3; echo started; wait",
                marker.display()
            );
            let launch = Launch {
                is_host_control: true,
                ..launch(&script)
            };
            let (process, _stdin, mut stdout) = HostProcess::start(&launch, &registry).unwrap();
            let mut line = [0; 8];
            stdout.read_exact(&mut line).await.unwrap();
            if is_dropped {
                drop(process);
            } else {
                process.stop().await;
            }
            for _ in 0..200 {
                if marker.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(marker.exists(), "{name}: it was not asked to end");
        }
    }

    #[tokio::test]
    async fn dropping_a_process_ends_its_group_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let (process, _stdin, mut stdout) =
            HostProcess::start(&launch("echo started; exec sleep 30"), &registry).unwrap();
        let pid = process.pid.unwrap();
        let mut line = [0; 8];
        stdout.read_exact(&mut line).await.unwrap();
        drop(process);
        for _ in 0..100 {
            if cm_platform::ProcessIdentity::of(pid).unwrap().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a dropped MCP server survived");
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[tokio::test]
    async fn batch_servers_start_without_expanding_variables_or_running_shell_operators() {
        let directory = tempfile::tempdir().unwrap();
        let batch = directory.path().join("test server.cmd");
        let injected = directory.path().join("injected");
        std::fs::write(
            &batch,
            "@echo off\r\necho %1\r\necho %2\r\necho %3\r\necho %4\r\n",
        )
        .unwrap();
        let launch = Launch {
            program: batch,
            args: vec![
                format!("a & echo injected > {}", injected.display()),
                "%CM_MCP_FIXTURE%".into(),
                "!CM_MCP_FIXTURE!".into(),
                "a\"&echo injected".into(),
            ],
            env: vec![("CM_MCP_FIXTURE".into(), "must-stay-private".into())],
            cwd: directory.path().to_owned(),
            server: "test:batch".into(),
            is_host_control: false,
        };
        let registry = ChildRegistry::new(directory.path().to_owned());
        let (process, stdin, mut stdout) = HostProcess::start(&launch, &registry).unwrap();
        drop(stdin);
        let mut output = String::new();
        tokio::time::timeout(Duration::from_secs(10), stdout.read_to_string(&mut output))
            .await
            .unwrap()
            .unwrap();
        process.finish().await;
        assert!(output.contains("%CM_MCP_FIXTURE%"));
        assert!(output.contains("!CM_MCP_FIXTURE!"));
        assert!(!output.contains("must-stay-private"));
        assert!(!injected.exists());
    }
}
