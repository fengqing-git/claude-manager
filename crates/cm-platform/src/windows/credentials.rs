#![allow(unsafe_code)]
//! Generic credentials in Windows Credential Manager, one blob each.

use std::ffi::OsStr;
use std::io;

use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
use windows_sys::Win32::Security::Credentials::*;

use crate::windows::security::wide;

pub(super) fn is_not_found(error: &io::Error) -> bool {
    error.raw_os_error().unwrap_or_default() == ERROR_NOT_FOUND as i32
}

pub(super) fn target(service: &str, account: &str) -> io::Result<Vec<u16>> {
    if service.is_empty() || service.len() > 255 || account.len() > 255 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid credential namespace",
        ));
    }
    wide(OsStr::new(&format!("{service}/{account}")))
}

pub(super) fn get_generic_password(service: &str, account: &str) -> io::Result<Vec<u8>> {
    let name = target(service, account)?;
    let mut credential = std::ptr::null_mut();
    // SAFETY: name is NUL terminated; the returned allocation is owned and freed below.
    if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
        return Err(io::Error::last_os_error());
    }
    struct Allocation(*mut CREDENTIALW);
    impl Drop for Allocation {
        fn drop(&mut self) {
            // SAFETY: this is the owned CredReadW allocation. The blob is writable.
            unsafe {
                let credential = &*self.0;
                if credential.CredentialBlobSize <= CRED_MAX_CREDENTIAL_BLOB_SIZE
                    && !credential.CredentialBlob.is_null()
                {
                    std::ptr::write_bytes(
                        credential.CredentialBlob,
                        0,
                        credential.CredentialBlobSize as usize,
                    );
                }
                CredFree(self.0.cast());
            }
        }
    }
    let allocation = Allocation(credential);
    // SAFETY: CredReadW succeeded and allocated one complete CREDENTIALW.
    let credential = unsafe { &*allocation.0 };
    let size = credential.CredentialBlobSize as usize;
    if size > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize
        || (size > 0 && credential.CredentialBlob.is_null())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid credential blob",
        ));
    }
    if size == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: the validated blob remains owned by allocation until after the copy.
    Ok(unsafe { std::slice::from_raw_parts(credential.CredentialBlob, size) }.to_vec())
}

pub(super) fn set_generic_password(service: &str, account: &str, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "credential exceeds Windows blob limit",
        ));
    }
    let mut name = target(service, account)?;
    let mut user = wide(OsStr::new(account))?;
    // SAFETY: zero is valid for every optional field; required fields are assigned below.
    let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
    credential.Type = CRED_TYPE_GENERIC;
    credential.TargetName = name.as_mut_ptr();
    credential.UserName = user.as_mut_ptr();
    credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
    credential.CredentialBlobSize = bytes.len() as u32;
    credential.CredentialBlob = bytes.as_ptr().cast_mut();
    // SAFETY: every referenced buffer is live for this synchronous call and length checked.
    if unsafe { CredWriteW(&credential, 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(super) fn delete_generic_password(service: &str, account: &str) -> io::Result<()> {
    let name = target(service, account)?;
    // SAFETY: name is a valid NUL-terminated target name.
    if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod credential_input_tests {
    use super::*;
    #[test]
    fn rejects_invalid_names_before_calling_credential_manager() {
        assert!(target("", "account").is_err());
        assert!(target("app\0other", "account").is_err());
        assert!(target("app", &"a".repeat(256)).is_err());
    }
    #[test]
    fn rejects_oversized_secrets_without_writing_anything() {
        let bytes = vec![0; CRED_MAX_CREDENTIAL_BLOB_SIZE as usize + 1];
        assert!(set_generic_password("test", "test", &bytes).is_err());
    }
}
