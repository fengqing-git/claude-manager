//! Starting a program with administrator rights after the usual Windows prompt, without waiting
//! for it. The prompt comes to the front when `owner` is a window of the foreground app.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows_sys::Win32::System::Threading::GetProcessId;
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::windows::security::{owned, wide};

/// How asking for administrator rights ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevatedStart {
    /// The program runs with administrator rights, as this process.
    Started { process_id: u32 },
    /// The person declined the prompt; nothing started.
    Declined,
}

/// Starts `program` with `parameters` as administrator once the person accepts the prompt.
/// Blocks while the prompt is open. `owner` is a window handle, or 0 for none.
pub fn start_elevated(
    program: &Path,
    parameters: &OsStr,
    owner: isize,
) -> io::Result<ElevatedStart> {
    let file = wide(program.as_os_str())?;
    let verb = wide(OsStr::new("runas"))?;
    let parameters = wide(parameters)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: owner as HWND,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: parameters.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // SAFETY: info is fully initialized with its size; its strings are NUL terminated and
    // outlive the call, which hands back the process handle in info.hProcess.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(code) if code == ERROR_CANCELLED as i32 => Ok(ElevatedStart::Declined),
            _ => Err(error),
        };
    }
    if info.hProcess.is_null() {
        return Err(io::Error::other(
            "the program started without a process handle",
        ));
    }
    let process = owned(info.hProcess)?;
    // SAFETY: process is an open process handle owned above.
    let process_id = unsafe { GetProcessId(process.as_raw_handle()) };
    if process_id == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(ElevatedStart::Started { process_id })
}
