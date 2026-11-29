//! This computer, as agents see it: the user's login environment (the one MCP servers on
//! this computer get), their home folder, and programs started as the user.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use super::process::{self, Launch};
use crate::children::ChildRegistry;
use crate::mcp::LoginEnvironment;
use crate::team::linux::Process;

/// The most kept of what a check prints.
const MAX_CHECK_OUTPUT: usize = 16 * 1024;

pub(crate) struct Computer {
    environment: Arc<LoginEnvironment>,
    children: ChildRegistry,
    home: PathBuf,
    /// Claude Manager's own `cm`: an agent's MCP configuration runs `cm team-task` to reach
    /// its main account. `None` when it cannot be found.
    cm: Option<PathBuf>,
}

/// What a short check printed.
pub(super) struct Ran {
    pub(super) code: Option<i32>,
    pub(super) stdout: String,
    pub(super) stderr: String,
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

    pub(super) fn cm(&self) -> Option<&Path> {
        self.cm.as_deref()
    }

    pub(super) fn home(&self) -> &Path {
        &self.home
    }

    /// The environment an agent starts with: the user's login environment, with what a
    /// program on Windows expects and the daemon's own environment lacks.
    pub(super) async fn environment(&self) -> Vec<(String, String)> {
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

    pub(super) fn spawn(&self, launch: &Launch) -> std::io::Result<Process> {
        process::spawn(launch, &self.children)
    }

    /// Starts `command` in this computer's shell at `cwd`, with the environment agents get:
    /// `sh -lc` on a Mac, Command Prompt on Windows. It is the user's own project setting, and
    /// reaches the shell exactly as written.
    pub(in crate::team) async fn shell(
        &self,
        cwd: PathBuf,
        command: &str,
    ) -> std::io::Result<Process> {
        let launch = shell_launch(command, self.environment().await, cwd)?;
        self.spawn(&launch)
    }

    /// Runs `program` with `args` and no input, in the home folder, for at most `limit`;
    /// what it prints is cut to 16 KiB per stream. Everything it started ends with it.
    pub(super) async fn check(
        &self,
        program: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<Ran, String> {
        let launch = Launch {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            env: self.environment().await,
            cwd: self.home.clone(),
            verbatim: None,
        };
        let mut command = process::command(&launch).map_err(|error| error.to_string())?;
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
                tokio::join!(bounded(stdout), bounded(stderr), child.wait());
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

async fn bounded(mut stream: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut kept = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(count) = stream.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        let room = MAX_CHECK_OUTPUT.saturating_sub(kept.len());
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

/// How a check command starts. Command Prompt reads its own command line: `/s /c "…"` drops
/// the outer quotes and runs the rest as typed, so the command goes in verbatim rather than
/// through the usual argument quoting, which would turn its `"` into `\"`.
fn shell_launch(
    command: &str,
    env: Vec<(String, String)>,
    cwd: PathBuf,
) -> std::io::Result<Launch> {
    #[cfg(windows)]
    let (program, args, verbatim) = (
        cm_platform::command_prompt()?,
        vec!["/d".to_owned(), "/s".to_owned(), "/c".to_owned()],
        Some(prompt_line(command)),
    );
    #[cfg(not(windows))]
    let (program, args, verbatim) = (
        PathBuf::from("/bin/sh"),
        vec!["-lc".to_owned(), command.to_owned()],
        None,
    );
    Ok(Launch {
        program,
        args,
        env,
        cwd,
        verbatim,
    })
}

/// What Command Prompt gets after `/d /s /c`.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "Command Prompt is Windows only")
)]
fn prompt_line(command: &str) -> String {
    format!("\"{command}\"")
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

    const AWKWARD: &str = r#"echo "a b" & echo x|findstr x & echo %PATH% > "out file.txt""#;

    #[test]
    fn command_prompt_gets_the_command_as_typed() {
        assert_eq!(prompt_line(AWKWARD), format!("\"{AWKWARD}\""));
        let launch = shell_launch(AWKWARD, Vec::new(), PathBuf::from("/repo")).unwrap();
        if cfg!(windows) {
            assert_eq!(launch.args, ["/d", "/s", "/c"]);
            assert_eq!(
                launch.verbatim.as_deref(),
                Some(prompt_line(AWKWARD).as_str())
            );
        } else {
            assert_eq!(launch.args, ["-lc", AWKWARD], "sh gets it as one argument");
            assert_eq!(launch.verbatim, None);
        }
    }

    /// Runs on Windows only: quotes, `&`, `|` and `%VAR%` reach Command Prompt untouched.
    #[cfg(windows)]
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test runs Command Prompt directly"
    )]
    fn command_prompt_runs_quotes_pipes_and_variables() {
        let folder = tempfile::tempdir().unwrap();
        let command = r#"echo "a b"& echo %CM_CHECK_PROBE%| findstr probe> "out file.txt""#;
        let launch = shell_launch(
            command,
            vec![("CM_CHECK_PROBE".to_owned(), "probe-ok".to_owned())],
            folder.path().to_owned(),
        )
        .unwrap();
        let mut runner = std::process::Command::new(&launch.program);
        std::os::windows::process::CommandExt::raw_arg(
            runner.args(&launch.args),
            launch.verbatim.as_deref().unwrap(),
        );
        let output = runner
            .current_dir(folder.path())
            .env("CM_CHECK_PROBE", "probe-ok")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "\"a b\"");
        let written = std::fs::read_to_string(folder.path().join("out file.txt")).unwrap();
        assert_eq!(written.trim(), "probe-ok");
    }
}
