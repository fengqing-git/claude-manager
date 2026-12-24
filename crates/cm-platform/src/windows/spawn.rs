use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
};

/// Starts `program` with no console, outliving the caller (the daemon, Notepad). It runs in the
/// system folder: in the caller's, it would keep that one from being renamed or deleted, and its
/// disk from being ejected, for as long as it runs.
pub fn spawn_detached(
    program: &Path,
    args: &[&OsStr],
    keep_env: impl Fn(&OsStr) -> bool,
) -> io::Result<u32> {
    let program = std::path::absolute(program)?;
    let command_prompt = crate::command_prompt()?;
    spawn_outliving(
        &program,
        args,
        kept(keep_env),
        command_prompt.parent(),
        DETACHED_PROCESS,
    )
}

/// Starts `program` in its own folder with `environment` alone and no console, as if the person
/// had opened it, outliving the caller.
pub(crate) fn spawn_with_environment(
    program: &Path,
    args: &[&OsStr],
    environment: impl IntoIterator<Item = (OsString, OsString)>,
) -> io::Result<u32> {
    spawn_outliving(
        program,
        args,
        environment,
        program.parent(),
        DETACHED_PROCESS,
    )
}

/// Starts a console program that needs a console of its own, one that never shows, outliving
/// the caller. Windows PowerShell started without any console (as [`spawn_detached`] does)
/// exits before it runs its command.
pub fn spawn_hidden_console(
    program: &Path,
    args: &[&OsStr],
    keep_env: impl Fn(&OsStr) -> bool,
) -> io::Result<u32> {
    spawn_outliving(program, args, kept(keep_env), None, CREATE_NO_WINDOW)
}

/// The variables of this program that `keep_env` accepts.
fn kept(keep_env: impl Fn(&OsStr) -> bool) -> impl Iterator<Item = (OsString, OsString)> {
    std::env::vars_os().filter(move |(key, _)| keep_env(key))
}

#[allow(clippy::disallowed_methods)] // These programs deliberately outlive their launching GUI/CLI.
fn spawn_outliving(
    program: &Path,
    args: &[&OsStr],
    environment: impl IntoIterator<Item = (OsString, OsString)>,
    folder: Option<&Path>,
    console: u32,
) -> io::Result<u32> {
    let _guard = crate::windows::inheritance::guard()?;
    let mut command = Command::new(program);
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    command
        .args(args)
        .env_clear()
        .envs(environment)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_PROCESS_GROUP | console);
    let child = command.spawn()?;
    let pid = child.id();
    // Windows closes process objects when the last handle closes; there are no zombies.
    drop(child);
    Ok(pid)
}

/// Windows does not require waitpid-style reaping after closing the process handle.
pub fn reap_in_background(_pid: u32) {}
