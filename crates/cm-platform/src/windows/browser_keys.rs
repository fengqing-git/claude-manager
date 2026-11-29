#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};

use cm_model::BrowserKeyId;
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use zeroize::Zeroizing;

use super::{
    SecretError, delete_generic_password, get_generic_password, is_not_found, keychain_error,
    set_generic_password,
};
use crate::BrowserEncryptionKey;
use crate::windows::security::{PrivateSecurity, current_sid, owned, wide};

pub(super) fn read(
    service: &str,
    id: BrowserKeyId,
) -> Result<Option<BrowserEncryptionKey>, SecretError> {
    let _guard = Lock::acquire(service, id).map_err(keychain_error)?;
    load(service, id)
}

fn load(service: &str, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
    let bytes = match get_generic_password(service, &format!("browser-key:{id}")) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(error) if is_not_found(&error) => return Ok(None),
        Err(error) => return Err(keychain_error(error)),
    };
    let bytes: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| SecretError::InvalidBrowserKey)?;
    Ok(Some(BrowserEncryptionKey::from_bytes(bytes)))
}

pub(super) fn insert(
    service: &str,
    id: BrowserKeyId,
    key: &BrowserEncryptionKey,
) -> Result<(), SecretError> {
    let _guard = Lock::acquire(service, id).map_err(keychain_error)?;
    // Credential Manager replaces values, so every mutation shares the same process-wide lock.
    match get_generic_password(service, &format!("browser-key:{id}")) {
        Ok(bytes) => {
            drop(Zeroizing::new(bytes));
            return Err(SecretError::BrowserKeyExists);
        }
        Err(error) if is_not_found(&error) => {}
        Err(error) => return Err(keychain_error(error)),
    }
    set_generic_password(service, &format!("browser-key:{id}"), key.as_bytes())
        .map_err(keychain_error)
}

pub(super) fn delete(service: &str, id: BrowserKeyId) -> Result<(), SecretError> {
    let _guard = Lock::acquire(service, id).map_err(keychain_error)?;
    remove(service, id)
}

/// Compares and deletes under one lock, so a key created between the two steps always survives.
pub(super) fn delete_if(
    service: &str,
    id: BrowserKeyId,
    owned: &dyn Fn(&BrowserEncryptionKey) -> bool,
) -> Result<bool, SecretError> {
    let _guard = Lock::acquire(service, id).map_err(keychain_error)?;
    let Some(key) = load(service, id)? else {
        return Ok(true);
    };
    if !owned(&key) {
        return Ok(false);
    }
    remove(service, id).map(|()| true)
}

fn remove(service: &str, id: BrowserKeyId) -> Result<(), SecretError> {
    match delete_generic_password(service, &format!("browser-key:{id}")) {
        Ok(()) => Ok(()),
        Err(error) if is_not_found(&error) => Ok(()),
        Err(error) => Err(keychain_error(error)),
    }
}

struct Lock(OwnedHandle);

impl Lock {
    fn acquire(service: &str, id: BrowserKeyId) -> io::Result<Self> {
        super::target(service, &format!("browser-key:{id}"))?;
        let sid = current_sid()?;
        let digest = Sha256::digest(format!("{sid}\0{service}\0{id}").as_bytes());
        let name = digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let name = wide(OsStr::new(&format!("Global\\CM-browser-key-{name}")))?;
        let security = PrivateSecurity::new()?;
        let attributes = security.attributes();
        // SAFETY: the private descriptor and terminated name remain live for this call.
        let mutex = owned(unsafe { CreateMutexW(&attributes, 0, name.as_ptr()) })?;
        // SAFETY: mutex is a valid owned synchronization handle.
        match unsafe { WaitForSingleObject(mutex.as_raw_handle(), 5000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(mutex)),
            WAIT_TIMEOUT => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "browser key storage is busy",
            )),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: this thread acquired the mutex and the owned handle is still valid.
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

#[cfg(test)]
#[path = "browser_keys_tests.rs"]
mod tests;
