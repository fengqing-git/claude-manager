//! This computer, as agents see it: the user's login environment (the one MCP servers on
//! this computer get), their home folder, and programs started as the user.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use super::catalog;
use super::process::{self, Launch};
use crate::children::ChildRegistry;
use crate::mcp::LoginEnvironment;
use crate::team::linux::Process;

/// The most kept of what a check prints.
const MAX_CHECK_OUTPUT: usize = 16 * 1024;
/// The most kept of a list of models, which can be some thousand long with every detail.
const MAX_LIST_OUTPUT: usize = 8 * 1024 * 1024;
/// How long a run's output may keep arriving after the program itself ended.
const DRAIN: Duration = Duration::from_secs(1);

pub(crate) struct Computer {
    environment: Arc<LoginEnvironment>,
    children: ChildRegistry,
    home: PathBuf,
    /// Claude Manager's own `cm`: an agent's MCP configuration runs `cm team-task` to reach
    /// its lead. `None` when it cannot be found.
    cm: Option<PathBuf>,
}

/// What a short check printed.
pub(crate) struct Ran {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// A short run of a program for what it prints, such as an agent's usage report: no input,
/// its own folder and environment, bounded in time and in output. What it prints on stderr
/// is never read.
pub(in crate::team) struct Run<'a> {
    pub(in crate::team) program: &'a Path,
    pub(in crate::team) args: &'a [&'a str],
    /// The whole environment; values may be secrets.
    pub(in crate::team) env: Vec<(String, String)>,
    pub(in crate::team) cwd: &'a Path,
    pub(in crate::team) limit: Duration,
    /// Most of stdout read; more ends the program and fails the run.
    pub(in crate::team) max_stdout: usize,
}

/// What a [`Run`] printed on stdout; how it ended says nothing more: readers go by what it
/// printed.
pub(in crate::team) struct Printed {
    pub(in crate::team) stdout: Vec<u8>,
}

/// Why a [`Run`] gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum RunFailure {
    Start,
    TimedOut,
    /// It printed more than `max_stdout`.
    TooLong,
}

impl Computer {
    pub(crate) fn new(
        environment: Arc<LoginEnvironment>,
        children: ChildRegistry,
        home: PathBuf,
        cm: Option<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self {
            environment,
            children,
            home,
            cm,
        })
    }

    pub(crate) fn cm(&self) -> Option<&Path> {
        self.cm.as_deref()
    }

    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    /// The environment an agent starts with: the user's login environment, with what a
    /// program on Windows expects and the daemon's own environment lacks.
    pub(crate) async fn environment(&self) -> Vec<(String, String)> {
        let login = self.environment.get().await;
        let mut variables: Vec<(String, String)> = login
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        if cfg!(windows) {
            supplement_windows(&mut variables);
        }
        variables
    }

    /// [`Self::environment`] for an agent that has a Codex home of its own: its sign-in,
    /// records and settings are there.
    pub(crate) async fn environment_of(&self, codex_home: Option<&Path>) -> Vec<(String, String)> {
        let mut variables = self.environment().await;
        if let Some(home) = codex_home {
            let home = home.display().to_string();
            catalog::set_variables(&mut variables, &[("CODEX_HOME", &home)]);
        }
        variables
    }

    pub(crate) fn spawn(&self, launch: &Launch) -> std::io::Result<Process> {
        process::spawn(launch, &self.children)
    }

    /// Runs `program` with `args` and no input, in the home folder, for at most `limit`;
    /// what it prints is cut to 16 KiB per stream. Everything it started ends with it.
    pub(crate) async fn check(
        &self,
        program: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        let env = self.environment().await;
        self.check_in(env, program, args, limit).await
    }

    /// [`Self::check`] with the environment `env`.
    pub(super) async fn check_in(
        &self,
        env: Vec<(String, String)>,
        program: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        let launch = Launch {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env,
            cwd: self.home.clone(),
        };
        self.ran(&launch, limit, MAX_CHECK_OUTPUT).await
    }

    /// Like [`Self::check`] for a program that prints a list: in `cwd`, with room for all of it.
    pub(super) async fn list_in(
        &self,
        cwd: &Path,
        env: Vec<(String, String)>,
        program: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        let launch = Launch {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env,
            cwd: cwd.to_owned(),
        };
        self.ran(&launch, limit, MAX_LIST_OUTPUT).await
    }

    /// Runs `launch` to its end with no input; at most `most` bytes per stream are kept.
    async fn ran(&self, launch: &Launch, limit: Duration, most: usize) -> Result<Ran, String> {
        let mut command = process::command(launch).map_err(|error| error.to_string())?;
        command
            .env_clear()
            .envs(launch.env.iter().map(|(name, value)| (name, value)))
            .current_dir(&launch.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = cm_platform::spawn_child(&mut command)
            .map_err(|error| crate::errors::Chain(&error).to_string())?;
        let pid = child.id();
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err("the program's pipes are missing".into());
        };
        let running = async {
            let (stdout, stderr, status) =
                tokio::join!(bounded(stdout, most), bounded(stderr, most), child.wait());
            (stdout, stderr, status)
        };
        let finished = tokio::time::timeout(limit, running).await;
        end_group(pid);
        let (stdout, stderr, status) = finished
            .map_err(|_| format!("it did not answer within {} seconds", limit.as_secs()))?;
        let status = status.map_err(|error| error.to_string())?;
        Ok(Ran {
            code: status.code(),
            stdout,
            stderr,
        })
    }
}

impl Computer {
    /// Runs `run` to its end, or until its time or output runs out; everything it started ends
    /// with it either way.
    pub(in crate::team) async fn run(&self, run: Run<'_>) -> Result<Printed, RunFailure> {
        let launch = Launch {
            program: run.program.to_owned(),
            args: run.args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: run.env,
            cwd: run.cwd.to_owned(),
        };
        let mut command = process::command(&launch).map_err(|_| RunFailure::Start)?;
        command
            .env_clear()
            .envs(launch.env.iter().map(|(name, value)| (name, value)))
            .current_dir(&launch.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = cm_platform::spawn_child(&mut command).map_err(|_| RunFailure::Start)?;
        let pid = child.id();
        let Some(stdout) = child.stdout.take() else {
            end_group(pid);
            return Err(RunFailure::Start);
        };
        let max = run.max_stdout;
        let running = async {
            let mut kept = Vec::new();
            {
                let reading = read_at_most(stdout, max, &mut kept);
                tokio::pin!(reading);
                tokio::select! {
                    fits = &mut reading => if fits {
                        let _ = child.wait().await;
                        Ok(())
                    } else {
                        // A program that printed too much is not waited for.
                        Err(RunFailure::TooLong)
                    },
                    _ = child.wait() => {
                        // Something it started may hold its output open: what arrives a
                        // moment longer is kept, and the rest ends with the group.
                        match tokio::time::timeout(DRAIN, &mut reading).await {
                            Ok(false) => Err(RunFailure::TooLong),
                            Ok(true) | Err(_) => Ok(()),
                        }
                    }
                }
            }?;
            Ok(Printed { stdout: kept })
        };
        let finished = tokio::time::timeout(run.limit, running).await;
        end_group(pid);
        finished.map_err(|_| RunFailure::TimedOut)?
    }
}

/// Reads `stream` to its end into `kept`; false once that would be more than `max` bytes.
async fn read_at_most(
    mut stream: impl tokio::io::AsyncRead + Unpin,
    max: usize,
    kept: &mut Vec<u8>,
) -> bool {
    let mut buffer = [0; 8192];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return true,
            Ok(count) => {
                if kept.len().saturating_add(count) > max {
                    return false;
                }
                kept.extend_from_slice(&buffer[..count]);
            }
        }
    }
}

/// Ends what a check left behind in its group.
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

async fn bounded(mut stream: impl tokio::io::AsyncRead + Unpin, most: usize) -> String {
    let mut kept = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(count) = stream.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        let room = most.saturating_sub(kept.len());
        kept.extend_from_slice(&buffer[..count.min(room)]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// The daemon on Windows keeps only a few variables; programs such as Node or Git also
/// look for these, which every Windows user session has.
fn supplement_windows(variables: &mut Vec<(String, String)>) {
    let get = |variables: &[(String, String)], name: &str| {
        variables
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };
    let Some(root) = get(variables, "SystemRoot") else {
        return;
    };
    let drive: String = root.chars().take(2).collect();
    let mut wanted = vec![
        ("SystemDrive", drive.clone()),
        ("ProgramData", format!(r"{drive}\ProgramData")),
        ("ProgramFiles", format!(r"{drive}\Program Files")),
        ("ComSpec", format!(r"{root}\System32\cmd.exe")),
    ];
    if let Some(profile) = get(variables, "USERPROFILE")
        && let Some((home_drive, home_path)) = profile.split_at_checked(2)
    {
        wanted.push(("HOMEDRIVE", home_drive.to_owned()));
        wanted.push(("HOMEPATH", home_path.to_owned()));
    }
    for (name, value) in wanted {
        if get(variables, name).is_none() {
            variables.push((name.to_owned(), value));
        }
    }
}

#[cfg(all(test, unix))]
impl Computer {
    /// Agents get exactly `environment`, and their programs are recorded in `pids`.
    pub(crate) fn fixed(
        environment: Vec<(String, String)>,
        pids: PathBuf,
        home: PathBuf,
        cm: Option<PathBuf>,
    ) -> Arc<Self> {
        Self::new(
            LoginEnvironment::fixed(crate::mcp::Environment::from_pairs(environment)),
            ChildRegistry::new(pids),
            home,
            cm,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_programs_get_the_variables_a_session_has() {
        let mut variables = vec![
            ("SystemRoot".to_owned(), r"C:\Windows".to_owned()),
            ("USERPROFILE".to_owned(), r"C:\Users\me".to_owned()),
            ("ProgramData".to_owned(), r"D:\Data".to_owned()),
        ];
        supplement_windows(&mut variables);
        let get = |name: &str| {
            variables
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("SystemDrive"), Some("C:"));
        assert_eq!(get("ProgramData"), Some(r"D:\Data"), "kept as it was");
        assert_eq!(get("ComSpec"), Some(r"C:\Windows\System32\cmd.exe"));
        assert_eq!(get("HOMEDRIVE"), Some("C:"));
        assert_eq!(get("HOMEPATH"), Some(r"\Users\me"));
    }
}
