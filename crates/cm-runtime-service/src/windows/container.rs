#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;
use std::os::windows::io::OwnedHandle;
use std::ptr::null_mut;

use uuid::Uuid;
use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows_sys::Win32::Security::{
    CopySid, FreeSid, GetLengthSid, ImpersonateLoggedOnUser, PSID, RevertToSelf, SID_AND_ATTRIBUTES,
};

use super::Peer;

pub(super) struct Sid(Vec<usize>);
impl Sid {
    pub(super) fn copy(source: PSID) -> io::Result<Self> {
        if source.is_null() {
            return Err(invalid("missing security identifier"));
        }
        // SAFETY: the caller supplies a SID returned by a Windows security API.
        let length = unsafe { GetLengthSid(source) };
        if !(8..=68).contains(&length) {
            return Err(invalid("invalid security identifier size"));
        }
        let mut data = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
        // SAFETY: aligned destination has at least length writable bytes.
        if unsafe { CopySid(length, data.as_mut_ptr().cast(), source) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(data))
    }
    pub(super) fn pointer(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }
    pub(super) fn text(value: &str) -> io::Result<Self> {
        let text = super::files::wide(std::ffi::OsStr::new(value))?;
        let mut sid = null_mut();
        // SAFETY: the fixed SID string is terminated and output is initialized.
        if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = Self::copy(sid);
        // SAFETY: ConvertStringSidToSidW owns a LocalAlloc allocation.
        unsafe { LocalFree(sid) };
        result
    }
}

pub(super) struct Impersonation(std::marker::PhantomData<*mut ()>);
impl Impersonation {
    pub(super) fn new(token: HANDLE) -> io::Result<Self> {
        // SAFETY: token is the authenticated requesting user's primary token.
        if unsafe { ImpersonateLoggedOnUser(token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(std::marker::PhantomData))
    }
}
impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: the thread-bound guard restores only this thread's prior service identity.
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
    }
}

pub(super) struct Container {
    pub(super) name: String,
    pub(super) package: Sid,
    pub(super) assets: Sid,
    pub(super) private_network: Sid,
    pub(super) token: OwnedHandle,
    pub(super) restricted: Option<super::s4u::RestrictedMetadata>,
    pub(super) kind: crate::container::GuestKind,
}

impl Container {
    pub(super) fn legacy_linux_sid(&self) -> io::Result<Sid> {
        if !matches!(self.kind, crate::container::GuestKind::Linux) {
            return Err(invalid("legacy Linux SID requires a Linux container"));
        }
        self.legacy_guest_sid()
    }

    pub(super) fn legacy_guest_sid(&self) -> io::Result<Sid> {
        if self.restricted.is_none() {
            return Err(invalid("legacy SID requires a restricted guest"));
        }
        let name = super::files::wide(std::ffi::OsStr::new(&self.name))?;
        let mut pointer = null_mut();
        // SAFETY: the immutable account name derives the old SID without creating a profile.
        let status =
            unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut pointer) };
        let result = if status < 0 {
            Err(io::Error::from_raw_os_error(status))
        } else {
            Sid::copy(pointer)
        };
        if !pointer.is_null() {
            // SAFETY: DeriveAppContainerSidFromAppContainerName allocated this SID.
            unsafe { FreeSid(pointer) };
        }
        result
    }

    pub(super) fn prepare(
        peer: &Peer,
        account: Uuid,
        domain: crate::container::GuestKind,
    ) -> io::Result<Self> {
        if peer.sid == "S-1-5-18" {
            return Err(invalid("guest requester cannot be LocalSystem"));
        }
        let name = crate::container::name(&peer.sid, account, domain);
        let prepared = super::s4u::prepare(peer, account, domain)?;
        Ok(Self {
            name,
            package: prepared.account,
            assets: prepared.assets,
            private_network: Sid::text("S-1-15-3-3")?,
            token: prepared.token,
            restricted: Some(prepared.metadata),
            kind: domain,
        })
    }

    pub(super) fn capabilities(&self) -> [SID_AND_ATTRIBUTES; 2] {
        [
            SID_AND_ATTRIBUTES {
                Sid: self.assets.pointer(),
                Attributes: 4,
            },
            SID_AND_ATTRIBUTES {
                Sid: self.private_network.pointer(),
                Attributes: 4,
            },
        ]
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
