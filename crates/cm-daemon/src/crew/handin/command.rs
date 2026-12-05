//! Running a command the person set: on this computer, in their login shell, in the project's
//! repository. The task reaches it only through environment variables; nothing of it is ever part
//! of the command line. It is bounded in time, what it prints is cut, and everything it started
//! ends with it.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;

/// Most bytes of standard output kept: its end.
pub(super) const MAX_STDOUT: usize = 64 * 1024;
/// Most bytes of standard error kept: its end, where errors are said.
const MAX_STDERR: usize = 8 * 1024;
/// How long output may still arrive after the command ended.
const DRAIN: Duration = Duration::from_secs(2);

/// The shell a command runs in: its program and what comes before the command.
#[derive(Debug, Clone)]
pub(super) struct Shell {
    pub(super) program: PathBuf,
    pub(super) args: Vec<String>,
}

impl Shell {
    /// The person's login shell, which reads their profile as a new terminal does.
    pub(super) fn login() -> Self {
        let (fallback, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &["-NoLogo", "-NonInteractive", "-Command"],
            )
        } else {
            ("/bin/sh", &["-l", "-c"])
        };
        Self {
            program: cm_platform::login_shell().unwrap_or_else(|| fallback.into()),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }
}

pub(super) struct Run<'a> {
    pub(super) shell: &'a Shell,
    pub(super) command: &'a str,
    pub(super) cwd: &'a Path,
    /// The whole environment; values may be secrets.
    pub(super) env: Vec<(String, String)>,
    pub(super) limit: Duration,
}

/// What a command that ran came to.
#[derive(Debug, Clone)]
pub(super) struct Ran {
    /// None: a signal ended it.
    pub(super) code: Option<i32>,
    pub(super) stdout: String,
    /// It printed more than [`MAX_STDOUT`]: only the end is there.
    pub(super) is_stdout_cut: bool,
    pub(super) stderr: String,
}

#[derive(Debug, Clone)]
pub(super) enum Failed {
    Start(String),
    TooSlow,
    Cancelled,
}

/// The end of a stream, `max` bytes of it.
struct Tail {
    bytes: Vec<u8>,
    max: usize,
    is_cut: bool,
}

impl Tail {
    fn new(max: usize) -> Self {
        Self {
            bytes: Vec::new(),
            max,
            is_cut: false,
        }
    }

    async fn read(&mut self, mut stream: impl AsyncRead + Unpin) {
        let mut buffer = [0; 8192];
        while let Ok(count @ 1..) = stream.read(&mut buffer).await {
            self.bytes.extend_from_slice(&buffer[..count]);
            if self.bytes.len() > 2 * self.max {
                self.trim();
            }
        }
    }

    fn trim(&mut self) {
        let extra = self.bytes.len().saturating_sub(self.max);
        if extra > 0 {
            self.bytes.drain(..extra);
            self.is_cut = true;
        }
    }

    fn text(&mut self) -> String {
        self.trim();
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

/// The command's process group, ended with this: once it ran, or when nothing waits for it.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        end_group(self.0);
    }
}

/// Ends what the command left behind.
fn end_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid.and_then(|pid| i32::try_from(pid).ok()) {
        let _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    #[cfg(windows)]
    if let Some(pid) = pid {
        cm_platform::terminate_child_job(pid);
    }
}

/// Runs `run` to its end, or until its time is up or it is cancelled.
pub(super) async fn run(run: Run<'_>, cancel: &CancellationToken) -> Result<Ran, Failed> {
    let mut command = tokio::process::Command::new(&run.shell.program);
    command
        .args(&run.shell.args)
        .arg(run.command)
        .env_clear()
        .envs(run.env.iter().map(|(name, value)| (name, value)))
        .current_dir(run.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child =
        cm_platform::spawn_child(&mut command).map_err(|error| Failed::Start(error.to_string()))?;
    let group = Group(child.id());
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(Failed::Start("its output cannot be read".into()));
    };
    let mut stdout = Tail::new(MAX_STDOUT);
    let mut stderr = Tail::new(MAX_STDERR);
    let ended = {
        let reading = async {
            tokio::join!(stdout.read(out), stderr.read(err));
        };
        let ending = async {
            tokio::pin!(reading);
            tokio::select! {
                () = &mut reading => child.wait().await,
                status = child.wait() => {
                    // Something it started may hold its output open: a moment more.
                    let _ = tokio::time::timeout(DRAIN, &mut reading).await;
                    status
                }
            }
        };
        tokio::select! {
            () = cancel.cancelled() => Err(Failed::Cancelled),
            ended = tokio::time::timeout(run.limit, ending) => match ended {
                Err(_) => Err(Failed::TooSlow),
                Ok(status) => status.map_err(|error| Failed::Start(error.to_string())),
            },
        }
    };
    drop(group);
    let status = ended?;
    let text = stdout.text();
    Ok(Ran {
        code: status.code(),
        stdout: text,
        is_stdout_cut: stdout.is_cut,
        stderr: stderr.text(),
    })
}

#[cfg(test)]
#[cfg(unix)]
pub(super) fn plain_shell() -> Shell {
    Shell {
        program: "/bin/sh".into(),
        args: vec!["-c".into()],
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    async fn ran(command: &str, limit: Duration) -> Result<Ran, Failed> {
        let shell = plain_shell();
        let dir = tempfile::tempdir().unwrap();
        let env = vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("CM_TASK_TITLE".to_owned(), "$(touch pwned); `x`".to_owned()),
        ];
        let command = Run {
            shell: &shell,
            command,
            cwd: dir.path(),
            env,
            limit,
        };
        run(command, &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn the_task_arrives_in_variables_that_are_never_run() {
        let command = r#"printf '%s|' "$CM_TASK_TITLE" "$HOME"; ls; echo oops >&2; exit 3"#;
        let ran = ran(command, Duration::from_secs(20)).await.unwrap();
        assert_eq!(ran.code, Some(3));
        // Nothing of the title ran, and nothing but the given environment is there.
        assert_eq!(ran.stdout, "$(touch pwned); `x`||");
        assert_eq!(ran.stderr, "oops\n");
    }

    #[tokio::test]
    async fn only_the_end_of_long_output_is_kept() {
        let command = "head -c 200000 /dev/zero | tr '\\0' a; echo; echo last";
        let ran = ran(command, Duration::from_secs(20)).await.unwrap();
        assert!(ran.is_stdout_cut);
        assert_eq!(ran.stdout.len(), MAX_STDOUT);
        assert!(ran.stdout.ends_with("a\nlast\n"));
    }

    #[tokio::test]
    async fn a_command_that_takes_too_long_is_ended_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let late = dir.path().join("late");
        let command = format!("(sleep 1; touch '{}') & sleep 30", late.display());
        let failed = ran(&command, Duration::from_millis(200)).await;
        assert!(matches!(failed, Err(Failed::TooSlow)), "{failed:?}");
        // One nobody waits for any more is ended too.
        let dropped = dir.path().join("dropped");
        let command = format!("(sleep 1; touch '{}') & sleep 30", dropped.display());
        let given_up = Duration::from_millis(200);
        let waited = tokio::time::timeout(given_up, ran(&command, Duration::from_secs(20))).await;
        assert!(waited.is_err(), "{waited:?}");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(
            !late.exists() && !dropped.exists(),
            "their groups were ended"
        );
    }
}
