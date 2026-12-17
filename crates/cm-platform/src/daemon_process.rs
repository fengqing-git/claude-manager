//! The background service that holds a data folder, looked at and stopped from outside: for a
//! daemon that keeps the socket but no longer answers, which no request can reach.
//!
//! Only a process that is verified as this app's `cm-daemon`, run by this user, is ever
//! stopped, and only that exact process: never its group, never by name. It is checked again
//! right before every signal, so a process id the system handed to another program in the
//! meantime is left alone.
//!
//! What counts as this app's daemon:
//! - the program file is named `cm-daemon` (`cm-daemon.exe` on Windows), as the kernel records
//!   it, and the process runs as this user (macOS: real and effective user ids; Windows: the
//!   token's user);
//! - macOS: the program sits in `<name>.app/Contents/MacOS/` and that bundle's identifier is
//!   this profile's app id, from any location: `/Applications`, a translocated copy, an older
//!   version;
//! - Windows: the program sits in the folder the installer recorded, or in this program's own
//!   folder;
//! - anywhere else (a build folder) only when this program is not the installed app either,
//!   which already honors the developer settings that point it at other programs.

use std::fs::TryLockError;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cm_model::Profile;
use thiserror::Error;

use crate::app_launch::APP_PROGRAM;
use crate::overrides::is_installed_app;
use crate::paths::Paths;
use crate::private_file::open_without_links;
use crate::process::ProcessIdentity;

#[cfg(windows)]
#[path = "windows/daemon_process.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "daemon_process/macos.rs"]
mod platform;

#[cfg(windows)]
const PROGRAM_NAME: &str = "cm-daemon.exe";
#[cfg(not(windows))]
const PROGRAM_NAME: &str = "cm-daemon";
/// `run/daemon.pid` holds a decimal process id and a line break.
const MAX_PID_FILE_BYTES: u64 = 32;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// How long a killed process may take to disappear.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// Why a process is not treated as this app's background service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Refusal {
    #[error("it runs as another user")]
    OtherUser,
    #[error("its program is not cm-daemon")]
    OtherProgram,
    #[error("its app bundle is another app")]
    OtherApp,
    #[error("its program is not in an installed copy of this app")]
    OtherLocation,
    #[error("its user or app could not be read")]
    Unreadable,
}

#[derive(Debug, Error)]
pub enum StopError {
    #[error("the process is not this app's background service: {0}")]
    NotVerified(Refusal),
    #[error("could not look at the process")]
    Inspect(#[source] io::Error),
    #[error("could not stop the process")]
    Signal(#[source] io::Error),
    #[error("the process was killed but is still running")]
    StillRunning,
}

/// How [`DaemonProcess::stop`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// It had exited, or its process id belongs to another program now.
    AlreadyGone,
    /// It exited on its own after being asked (SIGTERM).
    Terminated,
    /// It had to be killed.
    Killed,
}

/// A live process looked at as the background service of one profile.
#[derive(Debug, Clone)]
pub struct DaemonProcess {
    identity: ProcessIdentity,
    profile: Profile,
    verdict: Result<(), Refusal>,
}

/// What was learned about a process before judging it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facts {
    /// `None` when the process's user could not be read.
    pub(crate) is_same_user: Option<bool>,
    pub(crate) location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Location {
    /// macOS: in `<name>.app/Contents/MacOS/`, with the bundle's identifier when it has one.
    #[cfg_attr(windows, allow(dead_code))]
    Bundle(Option<String>),
    /// Windows: the folder the installer recorded, or this program's own folder.
    #[cfg_attr(not(windows), allow(dead_code))]
    InstallFolder,
    /// Anywhere else, such as a build folder.
    Elsewhere,
}

/// Whether the process is still the one that was looked at.
enum Current {
    Gone,
    Verified,
    Refused(Refusal),
}

impl DaemonProcess {
    /// Looks at the live process `pid` as `profile`'s background service; `None` when there is
    /// no such process. Blocking.
    pub fn inspect(pid: u32, profile: Profile) -> io::Result<Option<Self>> {
        let Some(identity) = ProcessIdentity::of(pid)? else {
            return Ok(None);
        };
        let facts = platform::facts(&identity)?;
        let verdict = judge(
            PROGRAM_NAME,
            &identity.executable,
            &facts,
            profile.app_id(),
            !is_installed_app(),
        );
        Ok(Some(Self {
            identity,
            profile,
            verdict,
        }))
    }

    pub fn pid(&self) -> u32 {
        self.identity.pid
    }

    /// The program file, as the kernel records it.
    pub fn executable(&self) -> &Path {
        &self.identity.executable
    }

    pub fn is_verified(&self) -> bool {
        self.verdict.is_ok()
    }

    pub fn refusal(&self) -> Option<Refusal> {
        self.verdict.err()
    }

    /// Whether the process runs `program`, comparing real paths; `None` when either can't be
    /// resolved.
    pub fn runs_program(&self, program: &Path) -> Option<bool> {
        Some(same_file_path(
            &real_path(self.executable())?,
            &real_path(program)?,
        ))
    }

    /// Stops the process when it is verified: macOS asks it to stop (SIGTERM, which the daemon
    /// handles like `system.shutdown`), then kills it (SIGKILL) after `grace`. Windows kills it
    /// at once: the daemon runs without a console, so none of the console events it listens
    /// for can reach it, and the only polite way is a request it no longer answers. Blocking.
    pub fn stop(&self, grace: Duration) -> Result<Stopped, StopError> {
        if let Err(refusal) = self.verdict {
            return Err(StopError::NotVerified(refusal));
        }
        platform::stop(self, grace)
    }

    /// Looks again, right before a signal, so a reused process id is never signalled.
    fn current(&self) -> Result<Current, StopError> {
        match Self::inspect(self.pid(), self.profile).map_err(StopError::Inspect)? {
            Some(now) if now.identity.is_same_process(&self.identity) => Ok(match now.verdict {
                Ok(()) => Current::Verified,
                Err(refusal) => Current::Refused(refusal),
            }),
            _ => Ok(Current::Gone),
        }
    }

    // Windows waits on the process handle instead.
    #[cfg_attr(windows, allow(dead_code))]
    fn is_running(&self) -> bool {
        matches!(ProcessIdentity::of(self.pid()), Ok(Some(now)) if now.is_same_process(&self.identity))
    }

    /// Waits up to `limit` for the process to exit; whether it did.
    #[cfg_attr(windows, allow(dead_code))]
    fn wait_until_gone(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if !self.is_running() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

/// Whether the live process `pid` is the app's own main program for `profile`, run by this
/// user: told the way the background service's is ([`DaemonProcess`]). Blocking.
pub fn is_app_process(pid: u32, profile: Profile) -> io::Result<bool> {
    let Some(identity) = ProcessIdentity::of(pid)? else {
        return Ok(false);
    };
    let facts = platform::facts(&identity)?;
    let verdict = judge(
        APP_PROGRAM,
        &identity.executable,
        &facts,
        profile.app_id(),
        !is_installed_app(),
    );
    Ok(verdict.is_ok())
}

/// Whether a process that runs `executable` is the app's program named `program`.
pub(crate) fn judge(
    program: &str,
    executable: &Path,
    facts: &Facts,
    app_id: &str,
    accepts_elsewhere: bool,
) -> Result<(), Refusal> {
    match facts.is_same_user {
        None => return Err(Refusal::Unreadable),
        Some(false) => return Err(Refusal::OtherUser),
        Some(true) => {}
    }
    let is_named = executable
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(program)
            } else {
                name == program
            }
        });
    if !is_named {
        return Err(Refusal::OtherProgram);
    }
    match &facts.location {
        Location::Bundle(Some(id)) if id == app_id => Ok(()),
        Location::Bundle(Some(_)) => Err(Refusal::OtherApp),
        Location::Bundle(None) => Err(Refusal::Unreadable),
        Location::InstallFolder => Ok(()),
        Location::Elsewhere if accepts_elsewhere => Ok(()),
        Location::Elsewhere => Err(Refusal::OtherLocation),
    }
}

/// The process `run/daemon.pid` names, believed only while some process holds
/// `run/daemon.lock`: a daemon that stopped cleanly removes the record, one that crashed leaves
/// it behind but no longer holds the lock. Checking the lock takes it for a moment when nobody
/// holds it; a daemon starting in that moment gives up, and its client starts it again.
pub fn recorded_daemon_pid(paths: &Paths) -> io::Result<Option<u32>> {
    let Some(pid) = read_pid_file(&paths.pid_file())? else {
        return Ok(None);
    };
    Ok(is_lock_held(&paths.lock_file())?.then_some(pid))
}

fn read_pid_file(path: &Path) -> io::Result<Option<u32>> {
    let file = match open_without_links(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(MAX_PID_FILE_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_PID_FILE_BYTES {
        return Ok(None);
    }
    Ok(text.trim().parse::<u32>().ok().filter(|pid| *pid > 0))
}

fn is_lock_held(path: &Path) -> io::Result<bool> {
    let file = match open_without_links(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn real_path(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path)
        .ok()
        .map(|path| crate::paths::without_verbatim_prefix(&path))
}

fn same_file_path(left: &Path, right: &Path) -> bool {
    if cfg!(windows) {
        match (left.to_str(), right.to_str()) {
            (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
            _ => left == right,
        }
    } else {
        left == right
    }
}

#[cfg(test)]
#[path = "daemon_process/tests.rs"]
mod tests;
