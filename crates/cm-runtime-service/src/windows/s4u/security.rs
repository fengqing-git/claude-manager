#![allow(unsafe_code)]

use std::io;
use std::mem::{offset_of, size_of};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Authorization::{
    GetSecurityInfo, SE_KERNEL_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

use super::super::{container::Sid, identity::sid_text, permissions::Descriptor};
use crate::s4u_policy::{ObjectAce, RestrictedTokenPolicy};

pub(super) fn harden(token: HANDLE, policy: &RestrictedTokenPolicy) -> io::Result<()> {
    replace(token, &policy.private_object_sddl()?)
}

pub(super) fn publish_process(process: HANDLE, policy: &RestrictedTokenPolicy) -> io::Result<()> {
    replace(process, &policy.process_sddl()?)?;
    inspect(process, |owner, protected, entries| {
        policy.verify_process_security(owner, protected, entries)
    })
}

fn replace(object: HANDLE, sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::parse(sddl)?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    // SAFETY: the descriptor owns this fixed private DACL and all outputs are live.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    if present == 0 || acl.is_null() {
        return Err(super::denied("guest kernel object has no private DACL"));
    }
    let owner = Sid::text(crate::s4u_policy::SYSTEM)?;
    // SAFETY: the suspended child's object handle has WRITE_OWNER and WRITE_DAC.
    let status = unsafe {
        SetSecurityInfo(
            object,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION
                | PROTECTED_DACL_SECURITY_INFORMATION,
            owner.pointer(),
            null_mut(),
            acl,
            null_mut(),
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

pub(super) fn verify(token: HANDLE, policy: &RestrictedTokenPolicy) -> io::Result<()> {
    inspect(token, |owner, protected, entries| {
        policy.verify_token_security(owner, protected, entries)
    })
}

fn inspect(
    object: HANDLE,
    verify: impl FnOnce(&str, bool, &[ObjectAce]) -> io::Result<()>,
) -> io::Result<()> {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the object has READ_CONTROL; each output remains live for this query.
    let status = unsafe {
        GetSecurityInfo(
            object,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let descriptor = Descriptor(descriptor);
    if acl.is_null() {
        return Err(super::denied("guest kernel object has no DACL"));
    }
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: Windows returned this live security descriptor and both outputs are writable.
    if unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut entries = Vec::new();
    // SAFETY: GetSecurityInfo returned the live ACL owned by descriptor.
    let count = unsafe { (*acl).AceCount };
    if count > 3 {
        return Err(super::denied("guest kernel object has unexpected grants"));
    }
    for index in 0..count {
        let mut value = null_mut();
        // SAFETY: index is bounded by the live ACL's count.
        if unsafe { GetAce(acl, u32::from(index), &mut value) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: GetAce returned an ACE whose header is available before checking its type.
        let header = unsafe { &*value.cast::<ACE_HEADER>() };
        if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE
            || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
        {
            return Err(super::denied("guest kernel object has an unexpected ACE"));
        }
        // SAFETY: the checked ACE type and size cover this header and its SID start.
        let allowed = unsafe { &*value.cast::<ACCESS_ALLOWED_ACE>() };
        let sid = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
        // SAFETY: Windows returned this SID inside the checked ACE.
        let sid_bytes = unsafe { GetLengthSid(sid) } as usize;
        if offset_of!(ACCESS_ALLOWED_ACE, SidStart) + sid_bytes > usize::from(header.AceSize) {
            return Err(super::denied("guest kernel object has a truncated SID"));
        }
        entries.push(ObjectAce {
            sid: sid_text(sid)?,
            mask: allowed.Mask,
            flags: header.AceFlags,
        });
    }
    verify(
        &sid_text(owner)?,
        control & SE_DACL_PROTECTED != 0,
        &entries,
    )
}
