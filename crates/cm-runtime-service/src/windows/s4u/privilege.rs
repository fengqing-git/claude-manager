#![allow(unsafe_code)]

use std::io;
use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_NO_TOKEN;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken, SetThreadToken,
};

pub(super) struct TcbGuard {
    previous: Option<OwnedHandle>,
    _effective: OwnedHandle,
    _thread: PhantomData<*mut ()>,
}

impl TcbGuard {
    pub(super) fn enter() -> io::Result<Self> {
        let mut previous = null_mut();
        // SAFETY: the current thread token is queried without changing it.
        let opened = unsafe {
            OpenThreadToken(
                GetCurrentThread(),
                TOKEN_QUERY | TOKEN_IMPERSONATE,
                1,
                &mut previous,
            )
        };
        let previous = if opened != 0 {
            // SAFETY: successful OpenThreadToken transferred this handle.
            Some(unsafe { OwnedHandle::from_raw_handle(previous) })
        } else if io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_TOKEN as i32) {
            None
        } else {
            return Err(io::Error::last_os_error());
        };
        if let Some(previous) = &previous
            && super::token::user(previous.as_raw_handle())? != "S-1-5-18"
        {
            return Err(super::denied(
                "S4U cannot replace a foreign impersonation context",
            ));
        }
        let mut process = null_mut();
        // SAFETY: this reads only the broker's primary token.
        if unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut process,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful OpenProcessToken transferred this handle.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        if super::token::user(process.as_raw_handle())? != "S-1-5-18" {
            return Err(super::denied("S4U requires the LocalSystem broker"));
        }
        let mut effective = null_mut();
        // SAFETY: this creates a private impersonation token; the process token is unchanged.
        if unsafe {
            DuplicateTokenEx(
                process.as_raw_handle(),
                TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_ADJUST_PRIVILEGES,
                null(),
                SecurityImpersonation,
                TokenImpersonation,
                &mut effective,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful DuplicateTokenEx transferred this handle.
        let effective = unsafe { OwnedHandle::from_raw_handle(effective) };
        let privilege_name: Vec<u16> = "SeTcbPrivilege\0".encode_utf16().collect();
        let mut luid = Default::default();
        // SAFETY: the fixed privilege name is terminated and the LUID output is live.
        if unsafe { LookupPrivilegeValueW(null(), privilege_name.as_ptr(), &mut luid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        // SAFETY: only the private duplicate is modified; no process-wide privilege state changes.
        if unsafe {
            AdjustTokenPrivileges(
                effective.as_raw_handle(),
                0,
                &state,
                0,
                null_mut(),
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(0) {
            return Err(error);
        }
        // SAFETY: the private token has TOKEN_IMPERSONATE and applies only to this thread.
        if unsafe { SetThreadToken(null(), effective.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            previous,
            _effective: effective,
            _thread: PhantomData,
        })
    }
}

impl Drop for TcbGuard {
    fn drop(&mut self) {
        let previous = self
            .previous
            .as_ref()
            .map_or(null_mut(), AsRawHandle::as_raw_handle);
        // SAFETY: the guard is thread-bound and restores exactly its saved token.
        if unsafe { SetThreadToken(null(), previous) } == 0 {
            std::process::abort();
        }
    }
}
