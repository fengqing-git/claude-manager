#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_DUPLICATE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeClientProcessId;
use windows_sys::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::InstalledRelease;
use crate::manifest::Role;

pub(super) struct Peer {
    pub identity: cm_platform::ProcessIdentity,
    pub sid: String,
    pub token: OwnedHandle,
    pub parent: Option<cm_platform::ProcessIdentity>,
}

impl Peer {
    pub(super) fn client(pipe: HANDLE, release: &InstalledRelease) -> io::Result<Self> {
        let mut pid = 0;
        // SAFETY: the connected named-pipe handle is live and pid is writable.
        if unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut peer = Self::process(pid)?;
        if !release.has_role(&peer.identity.executable, Role::Client) {
            return Err(denied("client is not the installed app"));
        }
        peer.parent = Some(peer.identity.clone());
        Ok(peer)
    }

    fn process(pid: u32) -> io::Result<Self> {
        let identity =
            cm_platform::ProcessIdentity::of(pid)?.ok_or_else(|| denied("peer has exited"))?;
        // SAFETY: this opens the attested numeric PID for query only.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful OpenProcess transfers its live handle.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let mut token = null_mut();
        // SAFETY: process and output handle remain live during the token query.
        if unsafe {
            OpenProcessToken(
                process.as_raw_handle(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful OpenProcessToken transferred the token handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let data = token_information(token.as_raw_handle(), TokenUser)?;
        // SAFETY: this aligned output was populated by TokenUser.
        let sid = sid_text(unsafe { (*(data.as_ptr().cast::<TOKEN_USER>())).User.Sid })?;
        if cm_platform::ProcessIdentity::of(pid)?.as_ref() != Some(&identity) {
            return Err(denied("peer identity changed"));
        }
        Ok(Self {
            identity,
            sid,
            token,
            parent: None,
        })
    }
}

pub(super) fn token_information(token: HANDLE, class: i32) -> io::Result<Vec<usize>> {
    let mut bytes = 0;
    // SAFETY: documented size query with a live token and output length.
    unsafe { GetTokenInformation(token, class, null_mut(), 0, &mut bytes) };
    if io::Error::last_os_error().raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
        || bytes == 0
        || bytes > 65536
    {
        return Err(denied("invalid token information length"));
    }
    let mut output = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
    // SAFETY: the aligned output contains at least the queried byte capacity.
    if unsafe { GetTokenInformation(token, class, output.as_mut_ptr().cast(), bytes, &mut bytes) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(output)
}

pub(super) fn sid_text(sid: *mut std::ffi::c_void) -> io::Result<String> {
    if sid.is_null() {
        return Err(denied("missing SID"));
    }
    let mut text = null_mut();
    // SAFETY: callers pass validated SIDs from Windows token/security APIs.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        let mut length = 0;
        // SAFETY: ConvertSidToStringSidW returns a terminated allocation; bound its scan.
        while length < 256 && unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        if length == 256 {
            return Err(denied("SID string exceeds limit"));
        }
        // SAFETY: the preceding bounded scan established the allocation extent.
        String::from_utf16(unsafe { std::slice::from_raw_parts(text, length) })
            .map_err(io::Error::other)
    })();
    // SAFETY: ConvertSidToStringSidW allocated this string with LocalAlloc.
    unsafe { LocalFree(text.cast()) };
    result
}

fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
