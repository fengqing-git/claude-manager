#![allow(unsafe_code)]

use std::io;
use std::mem::{offset_of, size_of, size_of_val};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HANDLE, LUID};
use windows_sys::Win32::Security::*;

use super::super::{
    container::Sid,
    identity::{sid_text, token_information},
    permissions::Descriptor,
};
use crate::s4u_policy::{RestrictedTokenPolicy, TokenGroup, TokenSnapshot};

pub(super) fn user(token: HANDLE) -> io::Result<String> {
    let data = token_information(token, TokenUser)?;
    sid_text(head::<TOKEN_USER>(&data)?.User.Sid)
}

pub(super) fn authentication(token: HANDLE) -> io::Result<LUID> {
    Ok(head::<TOKEN_STATISTICS>(&token_information(token, TokenStatistics)?)?.AuthenticationId)
}

pub(super) fn memberships(token: HANDLE) -> io::Result<Vec<TokenGroup>> {
    groups(token, TokenGroups)
}

pub(super) fn restrict(token: HANDLE, policy: &RestrictedTokenPolicy) -> io::Result<OwnedHandle> {
    let original = groups(token, TokenGroups)?;
    let mut disabled = std::collections::BTreeSet::from([policy.user.clone()]);
    for group in original {
        if policy.disables(&group) {
            disabled.insert(group.sid);
        }
    }
    let disabled: Vec<_> = disabled
        .iter()
        .map(|sid| Sid::text(sid))
        .collect::<io::Result<_>>()?;
    let disabled_entries: Vec<_> = disabled
        .iter()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.pointer(),
            Attributes: 0,
        })
        .collect();
    let restricting: Vec<_> = policy
        .allowed()
        .into_iter()
        .map(Sid::text)
        .collect::<io::Result<_>>()?;
    let restricting_entries: Vec<_> = restricting
        .iter()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.pointer(),
            Attributes: 0,
        })
        .collect();
    let mut restricted = null_mut();
    // SAFETY: SID owners and arrays remain live; this only modifies a newly allocated token.
    if unsafe {
        CreateRestrictedToken(
            token,
            DISABLE_MAX_PRIVILEGE,
            disabled_entries.len() as u32,
            disabled_entries.as_ptr(),
            0,
            null(),
            restricting_entries.len() as u32,
            restricting_entries.as_ptr(),
            &mut restricted,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreateRestrictedToken transferred this handle.
    let restricted = unsafe { OwnedHandle::from_raw_handle(restricted) };
    configure(restricted.as_raw_handle(), policy)?;
    Ok(restricted)
}

fn configure(token: HANDLE, policy: &RestrictedTokenPolicy) -> io::Result<()> {
    let sid = Sid::text(crate::s4u_policy::LOW_INTEGRITY)?;
    // SAFETY: Sid owns a valid Windows SID.
    let sid_bytes = unsafe { GetLengthSid(sid.pointer()) } as usize;
    let size = size_of::<TOKEN_MANDATORY_LABEL>() + sid_bytes;
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let base = storage.as_mut_ptr().cast::<u8>();
    // SAFETY: the allocation holds both the aligned label and its complete SID.
    let embedded = unsafe { base.add(size_of::<TOKEN_MANDATORY_LABEL>()) }.cast();
    // SAFETY: embedded has sid_bytes writable bytes and the source is a live valid SID.
    if unsafe { CopySid(sid_bytes as u32, embedded, sid.pointer()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the aligned label and embedded SID fit in storage.
    unsafe {
        base.cast::<TOKEN_MANDATORY_LABEL>()
            .write(TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES {
                    Sid: embedded,
                    Attributes: crate::s4u_policy::INTEGRITY,
                },
            });
    }
    // SAFETY: token is the owned new primary token; storage has the exact declared length.
    if unsafe { SetTokenInformation(token, TokenIntegrityLevel, base.cast(), size as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    {
        let _privilege = super::privilege::TcbGuard::enter()?;
        let session = 0u32;
        // SAFETY: only this new token's session is set; the effective broker token has TCB.
        if unsafe {
            SetTokenInformation(
                token,
                TokenSessionId,
                (&session as *const u32).cast(),
                size_of_val(&session) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    let descriptor = Descriptor::parse(&policy.private_object_sddl()?)?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    // SAFETY: descriptor owns a valid converted security descriptor and outputs are live.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    if present == 0 || acl.is_null() {
        return Err(super::denied("guest token has no default DACL"));
    }
    let default = TOKEN_DEFAULT_DACL { DefaultDacl: acl };
    // SAFETY: Windows copies the DACL while descriptor and default remain live.
    if unsafe {
        SetTokenInformation(
            token,
            TokenDefaultDacl,
            (&default as *const TOKEN_DEFAULT_DACL).cast(),
            size_of_val(&default) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    super::security::harden(token, policy)
}

pub(super) fn snapshot(token: HANDLE) -> io::Result<TokenSnapshot> {
    let user_data = token_information(token, TokenUser)?;
    let user = head::<TOKEN_USER>(&user_data)?.User;
    let statistics = head::<TOKEN_STATISTICS>(&token_information(token, TokenStatistics)?)?;
    let integrity_data = token_information(token, TokenIntegrityLevel)?;
    let integrity = head::<TOKEN_MANDATORY_LABEL>(&integrity_data)?;
    Ok(TokenSnapshot {
        user: sid_text(user.Sid)?,
        user_attributes: user.Attributes,
        authentication_id: (
            statistics.AuthenticationId.LowPart,
            statistics.AuthenticationId.HighPart,
        ),
        session: head::<u32>(&token_information(token, TokenSessionId)?)?,
        kind: statistics.TokenType,
        app_container: head::<u32>(&token_information(token, TokenIsAppContainer)?)?,
        integrity: sid_text(integrity.Label.Sid)?,
        groups: groups(token, TokenGroups)?,
        restricting: groups(token, TokenRestrictedSids)?,
        privileges: privileges(token)?,
    })
}

fn groups(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> io::Result<Vec<TokenGroup>> {
    let data = token_information(token, class)?;
    let count = head::<u32>(&data)? as usize;
    let offset = offset_of!(TOKEN_GROUPS, Groups);
    let bytes = count
        .checked_mul(size_of::<SID_AND_ATTRIBUTES>())
        .and_then(|size| offset.checked_add(size))
        .ok_or_else(|| super::denied("guest token group size overflow"))?;
    if bytes > size_of_val(data.as_slice()) {
        return Err(super::denied("invalid guest token groups"));
    }
    let mut result = Vec::with_capacity(count);
    for index in 0..count {
        // SAFETY: checked extent and Windows' aligned group array cover each entry.
        let item = unsafe {
            *data
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<SID_AND_ATTRIBUTES>()
                .add(index)
        };
        result.push(TokenGroup {
            sid: sid_text(item.Sid)?,
            attributes: item.Attributes,
        });
    }
    Ok(result)
}

fn privileges(token: HANDLE) -> io::Result<Vec<String>> {
    let data = token_information(token, TokenPrivileges)?;
    let count = head::<u32>(&data)? as usize;
    let offset = offset_of!(TOKEN_PRIVILEGES, Privileges);
    let bytes = count
        .checked_mul(size_of::<LUID_AND_ATTRIBUTES>())
        .and_then(|size| offset.checked_add(size))
        .ok_or_else(|| super::denied("guest privilege size overflow"))?;
    if bytes > size_of_val(data.as_slice()) {
        return Err(super::denied("invalid guest token privileges"));
    }
    let mut result = Vec::with_capacity(count);
    for index in 0..count {
        // SAFETY: the checked privilege array includes this entry.
        let privilege = unsafe {
            *data
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<LUID_AND_ATTRIBUTES>()
                .add(index)
        };
        let mut name = [0u16; 256];
        let mut size = name.len() as u32;
        // SAFETY: the LUID came from Windows and name is a bounded writable buffer.
        if unsafe { LookupPrivilegeNameW(null(), &privilege.Luid, name.as_mut_ptr(), &mut size) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        result.push(String::from_utf16(&name[..size as usize]).map_err(io::Error::other)?);
    }
    Ok(result)
}

fn head<T: Copy>(data: &[usize]) -> io::Result<T> {
    if size_of_val(data) < size_of::<T>() {
        return Err(super::denied("truncated token information"));
    }
    // SAFETY: Windows outputs and usize allocations are aligned for these token structures.
    Ok(unsafe { *data.as_ptr().cast::<T>() })
}
