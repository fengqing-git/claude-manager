//! Asking the user's shell what a command name runs in a new terminal window, after its
//! startup files have changed `PATH` and defined aliases and functions.

mod parse;
mod phrases;
mod script;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use nix::unistd::{Uid, User};
use thiserror::Error;

use crate::bounded::{CommandError, run_bounded};

/// Far more than 300 answers need. Output cut off here loses the end marker and so reads as
/// incomplete rather than as a shorter answer.
const MAX_OUTPUT: usize = 1024 * 1024;
/// What launchd gives apps, and so what a shell in a new terminal window starts from before
/// `path_helper` and startup files extend it.
const BASE_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// Keeps `type` answers in English and file names readable.
const LOCALE: &str = "en_US.UTF-8";

/// A shell Claude Manager knows how to ask about commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    Zsh,
    Bash,
    Fish,
}

impl ShellKind {
    /// Recognizes a shell by the file name of its program, such as `/bin/zsh` or
    /// `/opt/homebrew/bin/fish`.
    pub fn of(program: &Path) -> Option<Self> {
        match program.file_name()?.to_str()? {
            "zsh" => Some(Self::Zsh),
            "bash" => Some(Self::Bash),
            "fish" => Some(Self::Fish),
            _ => None,
        }
    }

    /// "zsh", "bash", or "fish".
    pub fn name(self) -> &'static str {
        match self {
            Self::Zsh => "zsh",
            Self::Bash => "bash",
            Self::Fish => "fish",
        }
    }
}

/// The current user's login shell as recorded in the user database, which is what Terminal
/// starts. `$SHELL` is not consulted: it is inherited and can be stale.
pub fn login_shell() -> Option<PathBuf> {
    current_user()
        .map(|user| user.shell)
        .filter(|shell| !shell.as_os_str().is_empty())
}

/// One thing a command name can run, in the order the shell looks them up. A function's
/// `file` is where it was defined, when the shell says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEntry {
    Alias { definition: String },
    Function { file: Option<String> },
    Builtin,
    Keyword,
    File { path: String },
}

/// What a new interactive login shell sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellReport {
    pub kind: ShellKind,
    /// `$PATH` split on `:` (empty entries dropped).
    pub path: Vec<String>,
    /// zsh: `${ZDOTDIR:-$HOME}`; fish: `$__fish_config_dir`; bash: None. Also None when empty.
    pub config_dir: Option<String>,
    /// Every asked name mapped to what it can run, first match first (empty = not found).
    pub commands: BTreeMap<String, Vec<ShellEntry>>,
}

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("{} is not a supported shell", .0.display())]
    Unsupported(PathBuf),
    #[error("{0:?} is not a command name that can be asked about")]
    InvalidName(String),
    #[error("could not run the shell")]
    Run(#[source] CommandError),
    #[error("the shell's answer was incomplete")]
    Incomplete,
}

/// Starts `shell` (an absolute path) the way a new terminal window does, as an interactive
/// login shell, with a minimal environment for `home`, and asks it about `names`: at most 300
/// plain command names. Blocking; gives up after `timeout`.
pub fn probe(
    shell: &Path,
    home: &Path,
    names: &[&str],
    timeout: Duration,
) -> Result<ShellReport, ProbeError> {
    // Where a relative program is looked up differs between platforms.
    let kind = match ShellKind::of(shell) {
        Some(kind) if shell.is_absolute() => kind,
        _ => return Err(ProbeError::Unsupported(shell.to_owned())),
    };
    let names = script::checked_names(names)?;
    let marker = script::new_marker();
    let command = shell_command(kind, shell, home, &script::build(kind, &marker, &names));
    let output = run_bounded(command, timeout, MAX_OUTPUT).map_err(ProbeError::Run)?;
    // The exit status is ignored because startup files often leave it nonzero; the markers
    // alone show whether the script ran to the end.
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse::report(kind, &marker, &names, &stdout).inspect_err(|_| {
        tracing::debug!(
            shell = kind.name(),
            status = %output.status,
            stdout_bytes = output.stdout.len(),
            "the shell's answer was incomplete"
        );
    })
}

/// The environment `shell` (an absolute path) ends up with after its startup files, started
/// the way a new terminal window starts it, as for [`probe`]. The values are the user's and
/// may be secrets: never log them. Blocking; gives up after `timeout`.
pub fn login_environment(
    shell: &Path,
    home: &Path,
    timeout: Duration,
) -> Result<Vec<(String, String)>, ProbeError> {
    let kind = match ShellKind::of(shell) {
        Some(kind) if shell.is_absolute() => kind,
        _ => return Err(ProbeError::Unsupported(shell.to_owned())),
    };
    let marker = script::new_marker();
    let script =
        format!("printf '%s\\0' '{marker} start'; /usr/bin/env -0; printf '%s\\0' '{marker} end'");
    let output = run_bounded(
        shell_command(kind, shell, home, &script),
        timeout,
        MAX_OUTPUT,
    )
    .map_err(ProbeError::Run)?;
    parse::environment(&output.stdout, marker.as_bytes()).ok_or(ProbeError::Incomplete)
}

fn shell_command(kind: ShellKind, shell: &Path, home: &Path, script: &str) -> Command {
    let mut command = Command::new(shell);
    command.args(["-l", "-i"]);
    if kind != ShellKind::Fish {
        // With job control, an interactive shell started from a process that has a terminal
        // tries to take that terminal over and stops itself, since it is not in the
        // terminal's foreground group. fish has no option to turn job control off.
        command.arg("+m");
    }
    command
        .arg("-c")
        .arg(script)
        .env_clear()
        .env("HOME", home)
        .env("SHELL", shell)
        .env("PATH", BASE_PATH)
        // What Terminal sets: startup files often skip their rest for `dumb`, as for Emacs.
        .env("TERM", "xterm-256color")
        .env("LANG", LOCALE)
        .env("LC_ALL", LOCALE)
        .current_dir(home);
    if let Some(user) = current_user().filter(|user| !user.name.is_empty()) {
        command.env("USER", &user.name).env("LOGNAME", &user.name);
    }
    if let Some(temp_dir) = std::env::var_os("TMPDIR") {
        command.env("TMPDIR", temp_dir);
    }
    command
}

fn current_user() -> Option<User> {
    User::from_uid(Uid::current())
        .inspect_err(|error| tracing::debug!(%error, "could not read the user database"))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_shells_by_program_name() {
        let cases = [
            ("/bin/zsh", Some(ShellKind::Zsh)),
            ("/bin/bash", Some(ShellKind::Bash)),
            ("/opt/homebrew/bin/bash", Some(ShellKind::Bash)),
            ("/opt/homebrew/bin/fish", Some(ShellKind::Fish)),
            ("zsh", Some(ShellKind::Zsh)),
            ("/bin/tcsh", None),
            ("/bin/sh", None),
            ("/usr/local/bin/zsh-5.9", None),
            ("/usr/local/bin/Fish", None),
            ("", None),
        ];
        for (program, expected) in cases {
            assert_eq!(ShellKind::of(Path::new(program)), expected, "{program:?}");
        }
    }

    #[test]
    fn names_each_shell_after_its_program() {
        for kind in [ShellKind::Zsh, ShellKind::Bash, ShellKind::Fish] {
            let program = Path::new("/bin").join(kind.name());
            assert_eq!(ShellKind::of(&program), Some(kind));
        }
    }

    #[test]
    fn refuses_unsupported_shells_without_running_them() {
        // Running anything in a missing home folder would fail with `Run` instead.
        for shell in ["/bin/tcsh", "zsh", "bin/bash"] {
            let error = probe(
                Path::new(shell),
                Path::new("/nonexistent"),
                &["ls"],
                Duration::from_secs(5),
            )
            .unwrap_err();
            assert!(
                matches!(&error, ProbeError::Unsupported(path) if path == Path::new(shell)),
                "{error:?}"
            );
        }
    }

    #[test]
    fn refuses_names_that_could_change_the_script_without_running_it() {
        for name in ["-x", "a b", "$(x)", ""] {
            let error = probe(
                Path::new("/bin/zsh"),
                Path::new("/nonexistent"),
                &["ls", name],
                Duration::from_secs(5),
            )
            .unwrap_err();
            assert!(
                matches!(&error, ProbeError::InvalidName(invalid) if invalid == name),
                "{error:?}"
            );
        }
    }

    #[test]
    fn finds_the_login_shell_in_the_user_database() {
        let shell = login_shell().expect("every macOS account has a login shell");
        assert!(shell.is_absolute(), "{}", shell.display());
    }

    #[test]
    fn login_environment_reads_startup_path_and_excludes_logout_noise() {
        for (shell, startup, logout) in [
            ("/bin/zsh", ".zshrc", ".zlogout"),
            ("/bin/bash", ".bash_profile", ".bash_logout"),
        ] {
            let home = tempfile::tempdir().unwrap();
            std::fs::write(
                home.path().join(startup),
                "printf 'startup noise'; export PATH=\"$HOME/test-bin:/usr/bin:/bin\"; export CM_MCP_FIXTURE='a=b value'\n",
            )
            .unwrap();
            std::fs::write(home.path().join(logout), "printf 'FAKE=logout\\0'\n").unwrap();
            let pairs = login_environment(Path::new(shell), home.path(), Duration::from_secs(5))
                .expect("a supported login shell must return its complete environment");
            let environment: BTreeMap<_, _> = pairs.into_iter().collect();
            assert_eq!(
                environment.get("PATH"),
                Some(&format!("{}/test-bin:/usr/bin:/bin", home.path().display()))
            );
            assert_eq!(
                environment.get("CM_MCP_FIXTURE").map(String::as_str),
                Some("a=b value")
            );
            assert!(!environment.contains_key("FAKE"));
        }
    }

    #[test]
    fn a_timed_out_login_shell_does_not_leave_its_children_running() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join(".zshrc"),
            "/bin/sleep 300 &\nprintf '%s\\n' $! > \"$HOME/child-pid\"\nwait\n",
        )
        .unwrap();
        // A busy Mac may need longer than the first limit to start the shell's child.
        let pid = [500, 5_000, 30_000].into_iter().find_map(|limit| {
            let result = login_environment(
                Path::new("/bin/zsh"),
                home.path(),
                Duration::from_millis(limit),
            );
            assert!(matches!(
                result,
                Err(ProbeError::Run(CommandError::TimedOut { .. }))
            ));
            let written = std::fs::read_to_string(home.path().join("child-pid")).ok()?;
            written.strip_suffix('\n')?.parse::<i32>().ok()
        });
        let pid = pid.expect("the shell starts its child in time");
        for _ in 0..3000 {
            if nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("a login shell descendant survived the timeout");
    }
}
