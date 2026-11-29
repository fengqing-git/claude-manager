//! Facts about other processes: executable, package identity, elevation.

#![allow(unsafe_code)]

use std::path::Path;

use windows::Win32::Foundation::{
    APPMODEL_ERROR_NO_APPLICATION, CloseHandle, E_ACCESSDENIED, ERROR_SUCCESS, HANDLE,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use super::wide;

/// Longest AppUserModelID Windows allows, plus the terminating NUL.
const USER_MODEL_ID_CAPACITY: usize = 131;
/// Long-path aware executables can exceed MAX_PATH.
const PATH_CAPACITY: usize = 32_768;

/// A process or token handle closed on drop.
pub(super) struct OwnedHandle(HANDLE);

impl OwnedHandle {
    pub(super) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful Open* call and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(super) fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
    // SAFETY: plain value arguments; the handle is owned from here on.
    unsafe { OpenProcess(access, false, pid) }.map(OwnedHandle)
}

/// The executable's full path, when Windows lets this process see it.
pub(super) fn executable(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer = vec![0u16; PATH_CAPACITY];
    let mut length = buffer.len() as u32;
    // SAFETY: `buffer` holds `length` units and outlives the call, which writes `length`.
    unsafe {
        QueryFullProcessImageNameW(
            process.raw(),
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// What people call the app: the executable's file name without `.exe`.
pub(super) fn app_name(executable: Option<&str>) -> String {
    executable
        .and_then(|path| Path::new(path).file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The AppUserModelID of a packaged (Store) app; `None` for ordinary programs.
pub(super) fn user_model_id(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer = [0u16; USER_MODEL_ID_CAPACITY];
    let mut length = buffer.len() as u32;
    // SAFETY: `buffer` holds `length` units and outlives the call.
    let result = unsafe {
        GetApplicationUserModelId(process.raw(), &mut length, Some(PWSTR(buffer.as_mut_ptr())))
    };
    if result == APPMODEL_ERROR_NO_APPLICATION || result != ERROR_SUCCESS {
        return None;
    }
    Some(wide::from_wide(&buffer)).filter(|id| !id.is_empty())
}

/// Whether `pid` runs with more rights than this process, which is when Windows' UIPI
/// silently drops our synthetic input to its windows and hides its interface.
pub(super) fn is_more_privileged(pid: u32) -> bool {
    // SAFETY: no arguments.
    if pid == unsafe { GetCurrentProcessId() } {
        return false;
    }
    // SAFETY: the pseudo handle needs no closing.
    if is_elevated(unsafe { GetCurrentProcess() }) == Some(true) {
        return false;
    }
    let Ok(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return false;
    };
    let mut token = HANDLE::default();
    // SAFETY: `token` receives a handle we close below.
    match unsafe { OpenProcessToken(process.raw(), TOKEN_QUERY, &mut token) } {
        Ok(()) => is_elevated_token(OwnedHandle(token)).unwrap_or(false),
        // A medium-integrity process may not read an elevated process's token.
        Err(error) => error.code() == E_ACCESSDENIED,
    }
}

fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    // SAFETY: `token` receives a handle owned below.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    is_elevated_token(OwnedHandle(token))
}

fn is_elevated_token(token: OwnedHandle) -> Option<bool> {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0u32;
    // SAFETY: `elevation` is the TOKEN_ELEVATION that TokenElevation fills, sized below.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        )
    }
    .ok()?;
    Some(elevation.TokenIsElevated != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_apps_after_their_executable() {
        assert_eq!(
            app_name(Some(r"C:\Windows\System32\notepad.exe")),
            "notepad"
        );
        assert_eq!(app_name(Some(r"D:\Apps\My App.v2.exe")), "My App.v2");
        assert_eq!(app_name(None), "unknown");
    }
}
