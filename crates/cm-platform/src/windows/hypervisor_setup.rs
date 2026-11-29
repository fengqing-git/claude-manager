//! Turning on Windows Hypervisor Platform, and restarting Windows to finish it. Only the
//! System32 copies of DISM and shutdown run, always with the same arguments; administrator
//! rights come only from the person accepting the usual Windows prompt.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::Command;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::hypervisor::EnableOutcome;
use crate::windows::security::{owned, wide};

const ENABLE_ARGUMENTS: &str =
    "/Online /Enable-Feature /FeatureName:HypervisorPlatform /All /NoRestart /Quiet";
/// No time-out: with one, shutdown also closes apps without letting them save.
const RESTART_ARGUMENTS: [&str; 5] = ["/r", "/t", "0", "/c", "Restart requested in Claude Manager"];

/// Runs DISM as administrator, after the Windows prompt, and waits for it. Blocking, for as
/// long as DISM takes, usually a minute or two.
pub fn enable_hypervisor_platform() -> io::Result<EnableOutcome> {
    let dism = wide(system_dir()?.join("dism.exe").as_os_str())?;
    let verb = wide(OsStr::new("runas"))?;
    let parameters = wide(OsStr::new(ENABLE_ARGUMENTS))?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: dism.as_ptr(),
        lpParameters: parameters.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: info is fully initialized with its size; its strings are NUL terminated and
    // outlive the call, which hands back the process handle in info.hProcess.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(code) if code == ERROR_CANCELLED as i32 => Ok(EnableOutcome::Cancelled),
            _ => Err(error),
        };
    }
    if info.hProcess.is_null() {
        return Err(io::Error::other("DISM started without a process handle"));
    }
    let process = owned(info.hProcess)?;
    // SAFETY: process is an open process handle owned above.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut code = 0;
    // SAFETY: process is open and code is writable storage for the exit code.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(EnableOutcome::from_exit_code(code))
}

/// Asks Windows to restart now. Open apps can still ask to save their work first, and the
/// person can cancel there. Returns once shutdown has accepted the request.
pub fn restart_windows() -> io::Result<()> {
    let mut command = Command::new(system_dir()?.join("shutdown.exe"));
    command.args(RESTART_ARGUMENTS);
    let output = crate::child::std_child_output(&mut command)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "shutdown.exe failed with exit code {:?}",
            output.status.code()
        )))
    }
}

/// `%SystemRoot%\System32`, from Windows rather than the environment.
fn system_dir() -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 260];
    for _ in 0..2 {
        // SAFETY: buffer has buffer.len() writable units.
        let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buffer[..len])));
        }
        // Too small: `len` is the size needed, terminating NUL included.
        buffer.resize(len.min(32768), 0);
    }
    Err(io::Error::other("the System32 path is too long"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_system32() {
        let dir = system_dir().unwrap();
        assert!(dir.is_absolute(), "{dir:?}");
        assert!(dir.join("dism.exe").is_file(), "{dir:?}");
        assert!(dir.join("shutdown.exe").is_file(), "{dir:?}");
    }
}
