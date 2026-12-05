//! The shell around a detached command: it outlives the connection with the command and writes
//! the command's exit code to a file beside its log, which cm-hostctl no longer can once its
//! connection is over.

use std::path::Path;

use tokio::process::Command;

#[cfg(windows)]
use super::command::POWERSHELL_PRELUDE;
use super::command::{Priority, shell_command};

/// Signals reach the command as usual; the wrapper stays to record how it ended. Its own
/// stderr is set aside so a shell's "Terminated" notes stay out of the command's log.
#[cfg(not(windows))]
const WRAPPER: &str = r#"out=$1; shift
trap ':' INT TERM HUP
exec 3>&2 2>/dev/null
"$@" 2>&3 3>&-
code=$?
umask 077
printf '%s\n' "$code" > "$out.tmp" && mv -f "$out.tmp" "$out"
exit "$code""#;

#[cfg(windows)]
const SCRIPT_VARIABLE: &str = "CM_HOSTCTL_SCRIPT";
#[cfg(windows)]
const EXIT_VARIABLE: &str = "CM_HOSTCTL_EXIT_FILE";

/// The command arrives in a variable, so it gets as long a command line as it would alone.
#[cfg(windows)]
const WRAPPER: &str = r#"$script = $env:CM_HOSTCTL_SCRIPT
$out = $env:CM_HOSTCTL_EXIT_FILE
Remove-Item Env:CM_HOSTCTL_SCRIPT, Env:CM_HOSTCTL_EXIT_FILE -ErrorAction SilentlyContinue
$powershell = [System.Diagnostics.Process]::GetCurrentProcess().MainModule.FileName
$encoded = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($script))
& $powershell -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand $encoded
$code = $LASTEXITCODE
[System.IO.File]::WriteAllText("$out.tmp", "$code`n")
Move-Item -LiteralPath "$out.tmp" -Destination $out -Force
exit $code"#;

/// `script` in the shell commands run in, with its exit code going to `exit_file`.
#[cfg(not(windows))]
pub(crate) fn detached_command(
    script: &str,
    env: &[(String, String)],
    priority: Priority,
    exit_file: &Path,
) -> Command {
    let shell = shell_command(script, Priority::Normal);
    let shell = shell.as_std();
    let mut arguments = vec!["-c".into(), WRAPPER.into(), "cm-detached".into()];
    arguments.push(exit_file.as_os_str().to_owned());
    arguments.push(shell.get_program().to_owned());
    arguments.extend(shell.get_args().map(ToOwned::to_owned));
    let mut command = super::command::at_priority("/bin/sh".into(), arguments, priority);
    command.envs(env.iter().map(|(name, value)| (name, value)));
    command
}

#[cfg(windows)]
pub(crate) fn detached_command(
    script: &str,
    env: &[(String, String)],
    priority: Priority,
    exit_file: &Path,
) -> Command {
    let mut command = shell_command(WRAPPER, priority);
    command
        .envs(env.iter().map(|(name, value)| (name, value)))
        .env(SCRIPT_VARIABLE, format!("{POWERSHELL_PRELUDE}\n{script}"))
        .env(EXIT_VARIABLE, exit_file);
    command
}
