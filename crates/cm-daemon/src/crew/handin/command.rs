//! Running a command the person set: on this computer, in their login shell, in the project's
//! repository. The task reaches it only through environment variables; nothing of it is ever part
//! of the command line. Only a few run at once, it is bounded in time, what it prints is cut, and
//! everything it started ends with it.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

#[cfg(unix)]
use cm_platform::ProcessTree;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::Semaphore;
use tokio::time::MissedTickBehavior;
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
use super::records::{Note, Records};

/// Most bytes of standard output kept: its end.
pub(super) const MAX_STDOUT: usize = 64 * 1024;
/// Most bytes of standard error kept: its end, where errors are said.
const MAX_STDERR: usize = 8 * 1024;
/// How long output may still arrive after the command ended.
const DRAIN: Duration = Duration::from_secs(2);
/// Most commands that run at once on this computer; the others wait their turn.
const MAX_RUNNING: usize = 4;
/// How often what a running command started is looked at.
const LOOK: Duration = Duration::from_millis(50);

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
    /// Counted from when the command starts, not while it waits for its turn.
    pub(super) limit: Duration,
    pub(super) runs: &'a Runs,
}

/// What the commands of one daemon share: the places they run in, and the notes kept of them.
pub(super) struct Runs {
    places: Semaphore,
    #[cfg(unix)]
    records: Records,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            places: Semaphore::new(MAX_RUNNING),
            #[cfg(unix)]
            records: Records::default(),
        }
    }
}

impl Runs {
    /// What runs is noted in `folder`, for the next daemon to end should this one crash.
    /// Windows ends it with the daemon, through its job object.
    pub(super) fn noted_in(folder: PathBuf) -> Self {
        #[cfg(windows)]
        let _ = folder;
        Self {
            #[cfg(unix)]
            records: Records::in_folder(folder),
            ..Self::default()
        }
    }

    /// Ends what the commands of an earlier daemon left running. Blocks.
    pub(super) fn end_left(&self) {
        #[cfg(unix)]
        self.records.end_left();
    }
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

/// What the command started, ended with this: once it ran, or when nothing waits for it. That
/// includes what moved to a session of its own, which ending its group does not reach.
struct Started {
    pid: Option<u32>,
    #[cfg(unix)]
    tree: ProcessTree,
    #[cfg(unix)]
    note: Option<Note>,
}

impl Started {
    fn new(pid: Option<u32>, runs: &Runs) -> Self {
        #[cfg(unix)]
        {
            let tree = pid.map(ProcessTree::of).unwrap_or_default();
            let note = runs.records.note();
            if let Some(note) = &note {
                note.keep(&tree);
            }
            Self { pid, tree, note }
        }
        #[cfg(windows)]
        {
            let _ = runs;
            Self { pid }
        }
    }

    /// Follows what it started since the last look: once its parent ends, only what was seen
    /// can still be found.
    fn look(&mut self) {
        #[cfg(unix)]
        if self.tree.follow()
            && let Some(note) = &self.note
        {
            note.keep(&self.tree);
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        #[cfg(unix)]
        self.tree.kill();
        end_group(self.pid);
        #[cfg(unix)]
        if let Some(note) = self.note.take() {
            note.remove();
        }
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

/// Runs `run` to its end, or until its time is up or it is cancelled, once it has its turn.
pub(super) async fn run(run: Run<'_>, cancel: &CancellationToken) -> Result<Ran, Failed> {
    let _place = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(Failed::Cancelled),
        place = run.runs.places.acquire() => {
            place.map_err(|error| Failed::Start(error.to_string()))?
        }
    };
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
    let mut started = Started::new(child.id(), run.runs);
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
        let ending = tokio::time::timeout(run.limit, ending);
        tokio::pin!(ending);
        let mut look = tokio::time::interval(LOOK);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = cancel.cancelled() => break Err(Failed::Cancelled),
                ended = &mut ending => break match ended {
                    Err(_) => Err(Failed::TooSlow),
                    Ok(status) => status.map_err(|error| Failed::Start(error.to_string())),
                },
                _ = look.tick() => started.look(),
            }
        }
    };
    drop(started);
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

    async fn ran_in(
        dir: &Path,
        runs: &Runs,
        command: &str,
        limit: Duration,
        cancel: &CancellationToken,
    ) -> Result<Ran, Failed> {
        let shell = plain_shell();
        let env = vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("CM_TASK_TITLE".to_owned(), "$(touch pwned); `x`".to_owned()),
        ];
        let command = Run {
            shell: &shell,
            command,
            cwd: dir,
            env,
            limit,
            runs,
        };
        run(command, cancel).await
    }

    async fn ran(command: &str, limit: Duration) -> Result<Ran, Failed> {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        ran_in(dir.path(), &Runs::default(), command, limit, &cancel).await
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

    #[tokio::test]
    async fn what_took_a_session_of_its_own_ends_with_the_command() {
        let dir = tempfile::tempdir().unwrap();
        // A child in a session of its own whose parent ends before the command does.
        let away = |late: &str| {
            format!(
                "(/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); sleep 3; open(F, q(>), shift)' \
                 {late} >/dev/null 2>&1 & sleep 0.5)"
            )
        };
        let runs = Runs::default();
        let (ends, slow, stopped) = (away("ends"), away("slow"), away("stopped"));
        let (ends, slow, stopped) = (
            format!("{ends}; echo ok"),
            format!("{slow}; sleep 30"),
            format!("{stopped}; sleep 30"),
        );
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            stop.cancel();
        });
        let never = CancellationToken::new();
        let (ends, slow, stopped) = tokio::join!(
            ran_in(dir.path(), &runs, &ends, Duration::from_secs(20), &never),
            ran_in(
                dir.path(),
                &runs,
                &slow,
                Duration::from_millis(1500),
                &never
            ),
            ran_in(
                dir.path(),
                &runs,
                &stopped,
                Duration::from_secs(20),
                &cancel
            ),
        );
        assert_eq!(ends.unwrap().stdout, "ok\n");
        assert!(matches!(slow, Err(Failed::TooSlow)), "{slow:?}");
        assert!(matches!(stopped, Err(Failed::Cancelled)), "{stopped:?}");
        tokio::time::sleep(Duration::from_millis(3000)).await;
        let late: Vec<&str> = ["ends", "slow", "stopped"]
            .into_iter()
            .filter(|name| dir.path().join(name).exists())
            .collect();
        assert_eq!(late, Vec::<&str>::new());
    }

    #[tokio::test]
    async fn only_a_few_commands_run_at_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("now")).unwrap();
        let command = "mkdir now/$$; ls now | wc -l >> counts; sleep 0.5; rmdir now/$$";
        let runs = Runs::default();
        let cancel = CancellationToken::new();
        let all = (0..2 * MAX_RUNNING)
            .map(|_| ran_in(dir.path(), &runs, command, Duration::from_secs(20), &cancel));
        for ran in futures::future::join_all(all).await {
            assert_eq!(ran.unwrap().code, Some(0));
        }
        let counts: Vec<usize> = std::fs::read_to_string(dir.path().join("counts"))
            .unwrap()
            .lines()
            .map(|line| line.trim().parse().unwrap())
            .collect();
        assert_eq!(counts.len(), 2 * MAX_RUNNING);
        let most = counts.into_iter().max().unwrap();
        assert!((2..=MAX_RUNNING).contains(&most), "{most} ran at once");
    }

    #[tokio::test]
    async fn waiting_for_a_turn_is_not_timed_and_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let runs = Runs::default();
        let every = u32::try_from(MAX_RUNNING).unwrap();
        let taken = runs.places.acquire_many(every).await.unwrap();
        let never = CancellationToken::new();
        let limit = Duration::from_secs(2);
        let waiting = ran_in(dir.path(), &runs, "echo ran", limit, &never);
        tokio::pin!(waiting);
        let early = tokio::time::timeout(Duration::from_millis(2500), &mut waiting).await;
        assert!(early.is_err(), "it waits for its turn: {early:?}");
        drop(taken);
        assert_eq!(waiting.await.unwrap().stdout, "ran\n");

        let taken = runs.places.acquire_many(every).await.unwrap();
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.cancel();
        });
        let given_up = ran_in(dir.path(), &runs, "echo ran", limit, &cancel).await;
        assert!(matches!(given_up, Err(Failed::Cancelled)), "{given_up:?}");
        drop(taken);
    }
}
