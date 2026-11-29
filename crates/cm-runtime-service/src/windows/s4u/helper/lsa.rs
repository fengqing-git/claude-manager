#![allow(unsafe_code)]

//! This computer's account domain and the helper's sign-in rights, through the local LSA.

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::STATUS_OBJECT_NAME_NOT_FOUND;
use windows_sys::Win32::Security::Authentication::Identity::{
    LSA_HANDLE, LSA_OBJECT_ATTRIBUTES, LSA_UNICODE_STRING, LsaAddAccountRights, LsaClose,
    LsaFreeMemory, LsaOpenPolicy, LsaQueryInformationPolicy, LsaRemoveAccountRights,
    POLICY_ACCOUNT_DOMAIN_INFO, POLICY_CREATE_ACCOUNT, POLICY_LOOKUP_NAMES,
    POLICY_VIEW_LOCAL_INFORMATION, PolicyAccountDomainInformation,
};

use crate::helper_account_policy::SIGN_IN_RIGHTS;
use crate::windows::{container::Sid, identity::sid_text};

struct Policy(LSA_HANDLE);

impl Drop for Policy {
    fn drop(&mut self) {
        // SAFETY: this handle came from LsaOpenPolicy and is closed once.
        unsafe { LsaClose(self.0) };
    }
}

fn open(access: i32) -> io::Result<Policy> {
    let attributes = LSA_OBJECT_ATTRIBUTES::default();
    let mut handle = 0;
    // SAFETY: a null system name selects this computer; the outputs stay live.
    super::super::nt(unsafe { LsaOpenPolicy(null(), &attributes, access as u32, &mut handle) })?;
    Ok(Policy(handle))
}

/// This computer's account domain SID (`S-1-5-21-a-b-c`), which every local account extends.
pub(crate) fn machine_domain() -> io::Result<String> {
    let policy = open(POLICY_VIEW_LOCAL_INFORMATION)?;
    let mut buffer = null_mut();
    // SAFETY: the open policy handle and output pointer are live; LSA allocates the result.
    super::super::nt(unsafe {
        LsaQueryInformationPolicy(policy.0, PolicyAccountDomainInformation, &mut buffer)
    })?;
    if buffer.is_null() {
        return Err(io::Error::other("account domain information is missing"));
    }
    // SAFETY: a successful query returns one POLICY_ACCOUNT_DOMAIN_INFO.
    let domain = unsafe { &*buffer.cast::<POLICY_ACCOUNT_DOMAIN_INFO>() };
    let sid = sid_text(domain.DomainSid);
    // SAFETY: LSA allocated this buffer; the SID text was copied out of it.
    unsafe { LsaFreeMemory(buffer) };
    sid
}

/// Grants the helper its batch logon and denies it console and Remote Desktop sign-in. Run on
/// every start, just before the logon, so a policy refresh that dropped them is undone.
pub(super) fn set_sign_in_rights(sid: &Sid) -> io::Result<()> {
    let policy = open(POLICY_CREATE_ACCOUNT | POLICY_LOOKUP_NAMES)?;
    let mut names: Vec<Vec<u16>> = SIGN_IN_RIGHTS
        .iter()
        .map(|right| right.encode_utf16().collect())
        .collect();
    let rights: Vec<LSA_UNICODE_STRING> = names
        .iter_mut()
        .map(|name| LSA_UNICODE_STRING {
            Length: (name.len() * 2) as u16,
            MaximumLength: (name.len() * 2) as u16,
            Buffer: name.as_mut_ptr(),
        })
        .collect();
    // SAFETY: the SID and the right names stay live for the call.
    super::super::nt(unsafe {
        LsaAddAccountRights(
            policy.0,
            sid.pointer(),
            rights.as_ptr(),
            rights.len() as u32,
        )
    })
}

/// Removes every right of the helper SID and its LSA account; none left is fine.
pub(super) fn remove_rights(sid: &Sid) -> io::Result<()> {
    let policy = open(POLICY_LOOKUP_NAMES)?;
    // SAFETY: the SID stays live; `true` removes all of its rights and its LSA account.
    let status = unsafe { LsaRemoveAccountRights(policy.0, sid.pointer(), true, null(), 0) };
    if status == STATUS_OBJECT_NAME_NOT_FOUND {
        return Ok(());
    }
    super::super::nt(status)
}
