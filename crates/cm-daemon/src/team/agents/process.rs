//! An agent's program on this computer, followed like a program in an account's Linux: text
//! in, output and the exit back, signals for pausing and stopping. On a Mac it leads a
//! process group of its own, and what it starts in other groups or sessions is followed
//! (`tree.rs`), so a stop and its end reach everything it started; on Windows each program
//! gets its own job without breakaway, which a stop ends whole.

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{ExitStatus, Signal};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::super::linux::Process;
use crate::children::ChildRegistry;
use crate::runtime::{SessionInput, SessionOutput};

/// How long output may keep arriving after the program exits.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// How often what the program started is looked at again while it runs.
#[cfg_attr(windows, allow(dead_code))]
const TREE_EVERY: Duration = Duration::from_secs(1);
/// Rounds of ending what is left once the program ended, and the pause between them.
#[cfg_attr(windows, allow(dead_code))]
const SWEEPS: u32 = 3;
#[cfg_attr(windows, allow(dead_code))]
const SWEEP_PAUSE: Duration = Duration::from_millis(100);
const CHUNK: usize = 16 * 1024;

/// What to start, already checked.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Launch {
    pub(super) program: PathBuf,
    pub(super) args: Vec<String>,
    /// The whole environment; values may be secrets.
    pub(super) env: Vec<(String, String)>,
    pub(super) cwd: PathBuf,
    /// On Windows, the rest of the command line exactly as written, after `args`: Command
    /// Prompt reads its own line, which the usual argument quoting would garble.
    #[cfg_attr(
        not(windows),
        allow(dead_code, reason = "only Windows has command lines")
    )]
    pub(super) verbatim: Option<String>,
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Launch")
            .field("program", &self.program)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// Starts `launch` with its input, output and errors piped.
pub(super) fn spawn(launch: &Launch, children: &ChildRegistry) -> io::Result<Process> {
    let mut command = command(launch)?;
    command
        .env_clear()
        .envs(launch.env.iter().map(|(name, value)| (name, value)))
        .current_dir(&launch.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = cm_platform::spawn_child(&mut command)?;
    let pid = child.id();
    if let Some(pid) = pid {
        children.record(pid);
    }
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(io::Error::other("the program's pipes are missing"));
    };
    let (input, inputs) = mpsc::channel(16);
    let (outputs, output) = mpsc::channel(64);
    let terminate = CancellationToken::new();
    let (writes, written) = mpsc::unbounded_channel();
    tokio::spawn(write(stdin, written));
    let readers = [
        tokio::spawn(read(stdout, outputs.clone(), SessionOutput::Stdout)),
        tokio::spawn(read(stderr, outputs.clone(), SessionOutput::Stderr)),
    ];
    let group = Group {
        child,
        pid,
        is_reaped: false,
        #[cfg(unix)]
        tree: super::tree::Tree::default(),
    };
    tokio::spawn(follow(
        group,
        inputs,
        writes,
        readers,
        outputs,
        terminate.clone(),
        children.clone(),
    ));
    Ok(Process {
        input,
        output,
        ending: None,
        terminate: terminate.clone(),
        // Dropping the process ends the program.
        _keep: Box::new(terminate.drop_guard()),
    })
}

struct Group {
    child: Child,
    pid: Option<u32>,
    /// Waited for: its pid may belong to another process from now on.
    is_reaped: bool,
    #[cfg(unix)]
    tree: super::tree::Tree,
}

impl Group {
    /// A pause interrupts the program's own group only, as Ctrl-C does; stops reach every
    /// descendant too.
    fn signal(&mut self, signal: Signal) {
        #[cfg(unix)]
        {
            let signal = match signal {
                Signal::Int => nix::sys::signal::Signal::SIGINT,
                Signal::Term => nix::sys::signal::Signal::SIGTERM,
                Signal::Kill => nix::sys::signal::Signal::SIGKILL,
                _ => return,
            };
            self.look();
            // Its group outlives it while members remain, and its id is not reused meanwhile.
            if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) {
                let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), signal);
            }
            if signal != nix::sys::signal::Signal::SIGINT {
                self.tree.signal(signal);
            }
        }
        // Windows has no signal a program without a console reliably gets: a pause or stop
        // ends the job, and the conversation it saved goes on from there.
        #[cfg(windows)]
        if matches!(signal, Signal::Int | Signal::Term | Signal::Kill) {
            self.kill();
        }
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        self.signal(Signal::Kill);
        #[cfg(windows)]
        if let Some(pid) = self.pid {
            cm_platform::terminate_child_job(pid);
        }
        let _ = self.child.start_kill();
    }

    /// Notes what the program started since the last look.
    fn look(&mut self) {
        #[cfg(unix)]
        self.tree.refresh(self.pid.filter(|_| !self.is_reaped));
    }

    /// Once the program ended: ends what it left behind, also what those started meanwhile.
    async fn sweep(&mut self) {
        #[cfg(unix)]
        for _ in 0..SWEEPS {
            self.tree.refresh(None);
            if self.tree.signal(nix::sys::signal::Signal::SIGKILL) == 0 {
                return;
            }
            tokio::time::sleep(SWEEP_PAUSE).await;
        }
    }
}

async fn follow(
    mut group: Group,
    mut inputs: mpsc::Receiver<SessionInput>,
    writes: mpsc::UnboundedSender<Option<Bytes>>,
    readers: [tokio::task::JoinHandle<()>; 2],
    outputs: mpsc::Sender<SessionOutput>,
    terminate: CancellationToken,
    children: ChildRegistry,
) {
    let mut is_inputs_open = true;
    let mut looks = tokio::time::interval(TREE_EVERY);
    looks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let status = loop {
        tokio::select! {
            status = group.child.wait() => break status,
            _ = looks.tick(), if cfg!(unix) => group.look(),
            input = inputs.recv(), if is_inputs_open => match input {
                Some(SessionInput::Data(bytes)) => {
                    let _ = writes.send(Some(bytes));
                }
                Some(SessionInput::Eof) => {
                    let _ = writes.send(None);
                }
                Some(SessionInput::Signal(signal)) => group.signal(signal),
                Some(_) => {}
                None => {
                    is_inputs_open = false;
                    group.kill();
                }
            },
            () = terminate.cancelled() => {
                group.kill();
                let status = group.child.wait().await;
                break status;
            }
        }
    };
    group.is_reaped = true;
    // What the program left running, in its group or elsewhere, ends with it.
    group.kill();
    group.sweep().await;
    for reader in readers {
        let _ = tokio::time::timeout(DRAIN_GRACE, reader).await;
    }
    if let Some(pid) = group.pid {
        children.forget(pid);
    }
    let exit = match status {
        Ok(status) => exit_status(status),
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not wait for an agent's program");
            ExitStatus::Code(-1)
        }
    };
    let _ = outputs.send(SessionOutput::Exit(exit)).await;
}

async fn write(
    mut stdin: tokio::process::ChildStdin,
    mut written: mpsc::UnboundedReceiver<Option<Bytes>>,
) {
    while let Some(Some(bytes)) = written.recv().await {
        if stdin.write_all(&bytes).await.is_err() {
            return;
        }
    }
    let _ = stdin.shutdown().await;
}

async fn read(
    mut stream: impl AsyncRead + Unpin,
    outputs: mpsc::Sender<SessionOutput>,
    wrap: fn(Bytes) -> SessionOutput,
) {
    let mut buffer = vec![0; CHUNK];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(count) => {
                let chunk = Bytes::copy_from_slice(&buffer[..count]);
                if outputs.send(wrap(chunk)).await.is_err() {
                    return;
                }
            }
        }
    }
}

fn exit_status(status: std::process::ExitStatus) -> ExitStatus {
    if let Some(code) = status.code() {
        return ExitStatus::Code(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Signal::from_number(signal)
                .map_or(ExitStatus::Code(128 + signal), ExitStatus::Signal);
        }
    }
    ExitStatus::Code(-1)
}

/// The program with its arguments; a Windows batch file through Command Prompt, with the
/// arguments quoted so nothing in them is expanded or run.
pub(super) fn command(launch: &Launch) -> io::Result<tokio::process::Command> {
    #[cfg(windows)]
    if launch.program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    }) {
        let path = cm_platform::without_verbatim_prefix(&launch.program);
        let program = path.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the program path is not Unicode",
            )
        })?;
        let line = crate::mcp::command::windows_batch_line(program, &launch.args)
            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
        let mut command = tokio::process::Command::new(cm_platform::command_prompt()?);
        command.args(["/e:on", "/v:off", "/d", "/s", "/c"]);
        command.raw_arg(line);
        return Ok(command);
    }
    let mut command = tokio::process::Command::new(&launch.program);
    command.args(&launch.args);
    #[cfg(windows)]
    if let Some(line) = &launch.verbatim {
        command.raw_arg(line);
    }
    Ok(command)
}
