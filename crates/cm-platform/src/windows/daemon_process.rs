//! Windows: the process's user from its token, its folder against the installed app's, and
//! termination through one handle that was checked first, so the process id can't be reused in
//! between.
#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    TerminateProcess, WaitForSingleObject,
};

use super::{Current, DaemonProcess, Facts, KILL_WAIT, Location, Refusal, StopError, Stopped};
use crate::process::{ProcessIdentity, identity};
use crate::windows::security::{current_sid, owned, process_sid};

pub(super) fn facts(identity: &ProcessIdentity) -> io::Result<Facts> {
    // A process this user can't even query (another user's, an elevated one) is unreadable.
    let is_same_user = match open(identity.pid, PROCESS_QUERY_LIMITED_INFORMATION) {
        Ok(Some(process)) => match (process_sid(process.as_raw_handle()), current_sid()) {
            (Ok(theirs), Ok(mine)) => Some(theirs == mine),
            _ => None,
        },
        Ok(None) | Err(_) => None,
    };
    Ok(Facts {
        is_same_user,
        location: location(&identity.executable),
    })
}

/// The installer's folder, or the one this program runs from (a daemon started next to it).
fn location(executable: &Path) -> Location {
    let Some(folder) = executable.parent().and_then(super::real_path) else {
        return Location::Elsewhere;
    };
    let own = std::env::current_exe()
        .ok()
        .and_then(|program| program.parent().and_then(super::real_path));
    let installed = crate::app::installed_app_dir().and_then(|dir| super::real_path(&dir));
    if [own, installed]
        .into_iter()
        .flatten()
        .any(|known| super::same_file_path(&known, &folder))
    {
        Location::InstallFolder
    } else {
        Location::Elsewhere
    }
}

pub(super) fn stop(process: &DaemonProcess, _grace: Duration) -> Result<Stopped, StopError> {
    match process.current()? {
        Current::Gone => return Ok(Stopped::AlreadyGone),
        Current::Refused(refusal) => return Err(StopError::NotVerified(refusal)),
        Current::Verified => {}
    }
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
    let Some(handle) = open(process.pid(), access).map_err(StopError::Signal)? else {
        return Ok(Stopped::AlreadyGone);
    };
    let raw = handle.as_raw_handle();
    // The same process as inspected, through the handle that will terminate it.
    match identity(raw, process.pid()).map_err(StopError::Inspect)? {
        Some(now) if now.is_same_process(&process.identity) => {}
        _ => return Ok(Stopped::AlreadyGone),
    }
    let is_same_user = matches!(
        (process_sid(raw), current_sid()),
        (Ok(theirs), Ok(mine)) if theirs == mine
    );
    if !is_same_user {
        return Err(StopError::NotVerified(Refusal::OtherUser));
    }
    // SAFETY: `raw` is a live handle with PROCESS_TERMINATE to the process checked above; the
    // handle keeps that process object, so its id can't be reused while it is open.
    if unsafe { TerminateProcess(raw, 1) } == 0 {
        let error = io::Error::last_os_error();
        // SAFETY: the handle is still open and has PROCESS_SYNCHRONIZE.
        if unsafe { WaitForSingleObject(raw, 0) } == WAIT_OBJECT_0 {
            return Ok(Stopped::AlreadyGone);
        }
        return Err(StopError::Signal(error));
    }
    let timeout = u32::try_from(KILL_WAIT.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the handle is still open and has PROCESS_SYNCHRONIZE.
    match unsafe { WaitForSingleObject(raw, timeout) } {
        WAIT_OBJECT_0 => Ok(Stopped::Killed),
        WAIT_TIMEOUT => Err(StopError::StillRunning),
        _ => Err(StopError::Signal(io::Error::last_os_error())),
    }
}

/// A handle to the process, or `None` when there is no process with this id.
fn open(pid: u32, access: u32) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: OpenProcess only reads its arguments; a returned handle is owned by `owned`.
    match owned(unsafe { OpenProcess(access, 0, pid) }) {
        Ok(handle) => Ok(Some(handle)),
        Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => Ok(None),
        Err(error) => Err(error),
    }
}
