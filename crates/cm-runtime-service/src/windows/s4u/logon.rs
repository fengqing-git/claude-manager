#![allow(unsafe_code)]

use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HANDLE, LUID};
use windows_sys::Win32::Security::Authentication::Identity::*;
use windows_sys::Win32::Security::*;

use super::super::container::Sid;
use super::{account::Account, privilege::TcbGuard};

struct LogonProcess(HANDLE);
impl Drop for LogonProcess {
    fn drop(&mut self) {
        // SAFETY: this is the handle returned by LsaRegisterLogonProcess.
        unsafe { LsaDeregisterLogonProcess(self.0) };
    }
}
struct Profile(*mut std::ffi::c_void);
impl Drop for Profile {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: LsaLogonUser allocated this profile buffer.
            unsafe { LsaFreeReturnBuffer(self.0) };
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("S4U logon NTSTATUS=0x{status:08x} substatus=0x{substatus:08x}: {source}")]
struct LogonFailure {
    status: u32,
    substatus: u32,
    #[source]
    source: io::Error,
}

/// Whether `LsaLogonUser` itself refused the logon for a reason a policy sets, rather than the
/// service failing to ask.
pub(super) fn refused_by_policy(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<LogonFailure>())
        .is_some_and(|failure| {
            crate::helper_account_policy::is_policy_logon(failure.status)
                || crate::helper_account_policy::is_policy_logon(failure.substatus)
        })
}

/// A fresh S4U logon of `account`. Local requesters use `Network`, as they always have;
/// helpers use `Batch`, which the hardening baselines that deny local accounts network sign-in
/// leave alone, with `network` (the NETWORK SID) added as a local group so NETWORK deny ACEs
/// still apply once it is deny-only.
pub(super) fn create(
    account: &Account,
    kind: SECURITY_LOGON_TYPE,
    tag: &Sid,
    assets: &Sid,
    logon: &Sid,
    network: Option<&Sid>,
) -> io::Result<(OwnedHandle, LUID)> {
    let _privilege = TcbGuard::enter()?;
    let name = lsa_string(b"CMRuntime\0");
    let mut handle = null_mut();
    let mut mode = 0;
    // SAFETY: the constant LSA name and output storage remain live.
    super::nt(unsafe { LsaRegisterLogonProcess(&name, &mut handle, &mut mode) })?;
    let process = LogonProcess(handle);
    let package_name = lsa_string(b"MICROSOFT_AUTHENTICATION_PACKAGE_V1_0\0");
    let mut package = 0;
    // SAFETY: the registered handle and constant package name are valid.
    super::nt(unsafe { LsaLookupAuthenticationPackage(process.0, &package_name, &mut package) })?;
    let mut source = TOKEN_SOURCE {
        SourceName: (*b"CMRunS4U").map(|byte| byte as i8),
        SourceIdentifier: Default::default(),
    };
    // SAFETY: output is a live LUID and the OS guarantees local uniqueness.
    if unsafe { AllocateLocallyUniqueId(&mut source.SourceIdentifier) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let user: Vec<u16> = account.user.encode_utf16().chain([0]).collect();
    let domain: Vec<u16> = account.domain.encode_utf16().chain([0]).collect();
    let header = size_of::<MSV1_0_S4U_LOGON>();
    let user_bytes = user
        .len()
        .checked_mul(2)
        .ok_or_else(|| super::denied("S4U account size overflow"))?;
    let domain_bytes = domain
        .len()
        .checked_mul(2)
        .ok_or_else(|| super::denied("S4U domain size overflow"))?;
    if user_bytes > u16::MAX as usize || domain_bytes > u16::MAX as usize {
        return Err(super::denied("S4U name exceeds limit"));
    }
    let bytes = header + user_bytes + domain_bytes;
    let mut input = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let base = input.as_mut_ptr().cast::<u8>();
    // SAFETY: both strings are copied inside the allocated contiguous authentication buffer.
    unsafe {
        std::ptr::copy_nonoverlapping(user.as_ptr().cast::<u8>(), base.add(header), user_bytes);
        std::ptr::copy_nonoverlapping(
            domain.as_ptr().cast::<u8>(),
            base.add(header + user_bytes),
            domain_bytes,
        );
        base.cast::<MSV1_0_S4U_LOGON>().write(MSV1_0_S4U_LOGON {
            MessageType: MsV1_0S4ULogon,
            Flags: MSV1_0_S4U_LOGON_FLAG_CHECK_LOGONHOURS,
            UserPrincipalName: LSA_UNICODE_STRING {
                Length: (user_bytes - 2) as u16,
                MaximumLength: user_bytes as u16,
                Buffer: base.add(header).cast(),
            },
            DomainName: LSA_UNICODE_STRING {
                Length: (domain_bytes - 2) as u16,
                MaximumLength: domain_bytes as u16,
                Buffer: base.add(header + user_bytes).cast(),
            },
        });
    }
    let mut entries = vec![
        SID_AND_ATTRIBUTES {
            Sid: tag.pointer(),
            Attributes: crate::s4u_policy::ENABLED,
        },
        SID_AND_ATTRIBUTES {
            Sid: assets.pointer(),
            Attributes: crate::s4u_policy::ENABLED,
        },
        SID_AND_ATTRIBUTES {
            Sid: logon.pointer(),
            Attributes: crate::s4u_policy::LOGON_ID | 7,
        },
    ];
    if let Some(network) = network {
        // Mandatory, enabled by default and enabled, like the logon type group LSA adds.
        entries.push(SID_AND_ATTRIBUTES {
            Sid: network.pointer(),
            Attributes: 7,
        });
    }
    let offset = offset_of!(TOKEN_GROUPS, Groups);
    let group_bytes = offset + size_of::<SID_AND_ATTRIBUTES>() * entries.len();
    let mut groups = vec![0usize; group_bytes.div_ceil(size_of::<usize>())];
    // SAFETY: the aligned group buffer includes the count plus every entry.
    unsafe {
        groups
            .as_mut_ptr()
            .cast::<u32>()
            .write(entries.len() as u32);
        std::ptr::copy_nonoverlapping(
            entries.as_ptr(),
            groups.as_mut_ptr().cast::<u8>().add(offset).cast(),
            entries.len(),
        );
    }
    let mut profile = Profile(null_mut());
    let mut profile_bytes = 0;
    let mut authentication = LUID::default();
    let mut token = null_mut();
    let mut quotas = QUOTA_LIMITS::default();
    let mut substatus = 0;
    // SAFETY: every pointer is backed by live, bounded storage until LSA returns.
    let status = unsafe {
        LsaLogonUser(
            process.0,
            &name,
            kind,
            package,
            base.cast(),
            bytes as u32,
            groups.as_ptr().cast(),
            &source,
            &mut profile.0,
            &mut profile_bytes,
            &mut authentication,
            &mut token,
            &mut quotas,
            &mut substatus,
        )
    };
    let token = if token.is_null() {
        None
    } else {
        // SAFETY: a non-null LsaLogonUser token handle is owned by the caller.
        Some(unsafe { OwnedHandle::from_raw_handle(token) })
    };
    if let Err(source) = super::nt(status) {
        return Err(io::Error::new(
            source.kind(),
            LogonFailure {
                status: status as u32,
                substatus: substatus as u32,
                source,
            },
        ));
    }
    let token = token.ok_or_else(|| super::denied("S4U returned no token"))?;
    let mut primary = null_mut();
    // SAFETY: LSA's impersonation token is duplicated into a private primary token.
    if unsafe {
        DuplicateTokenEx(
            token.as_raw_handle(),
            TOKEN_ALL_ACCESS,
            null(),
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful DuplicateTokenEx transferred this primary token handle.
    Ok((
        unsafe { OwnedHandle::from_raw_handle(primary) },
        authentication,
    ))
}

fn lsa_string(value: &'static [u8]) -> LSA_STRING {
    LSA_STRING {
        Length: (value.len() - 1) as u16,
        MaximumLength: value.len() as u16,
        Buffer: value.as_ptr().cast_mut(),
    }
}
