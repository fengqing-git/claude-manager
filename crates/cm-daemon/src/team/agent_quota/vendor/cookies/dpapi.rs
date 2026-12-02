//! A Chromium profile's cookie key on Windows: `Local State` `os_crypt.encrypted_key`, unwrapped
//! by the current user's DPAPI (`CryptUnprotectData`, never showing a prompt).

#![allow(unsafe_code)]

use std::ptr;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
};
use zeroize::Zeroizing;

use super::chromium::Chromium;
use super::crypto::wrapped_key;
use super::unlock::{CookieKey, Unlock};

/// `Local State` is a few hundred KiB at most.
const MAX_LOCAL_STATE_BYTES: u64 = 8 * 1024 * 1024;

pub(super) struct Dpapi;

impl Unlock for Dpapi {
    fn key(&self, browser: &Chromium) -> Option<CookieKey> {
        let path = browser.user_data.join("Local State");
        let state = super::super::credential::read_small(&path, MAX_LOCAL_STATE_BYTES).ok()??;
        let wrapped = wrapped_key(&state)?;
        let Some(key) = unprotect(&wrapped) else {
            tracing::debug!(browser = browser.name, "browser cookie key unavailable");
            return None;
        };
        let key: [u8; 32] = key.as_slice().try_into().ok()?;
        Some(CookieKey::Gcm(Zeroizing::new(key)))
    }
}

/// The unwrapped bytes; `None` when DPAPI refuses (another user's blob, a corrupt one).
fn unprotect(wrapped: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(wrapped.len()).ok()?,
        pbData: wrapped.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // SAFETY: `input` points at `wrapped`, which outlives the call and which DPAPI only reads;
    // the optional description, entropy, reserved and prompt pointers are null as allowed;
    // `output` is a valid blob DPAPI fills with memory it allocates.
    let is_unwrapped = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    } != 0;
    if !is_unwrapped || output.pbData.is_null() {
        return None;
    }
    let length = usize::try_from(output.cbData).ok();
    // SAFETY: on success DPAPI returned `cbData` bytes at `pbData`, allocated with LocalAlloc
    // and owned by this function until the LocalFree below.
    let bytes =
        length.map(|length| unsafe { std::slice::from_raw_parts_mut(output.pbData, length) });
    let key = bytes.as_ref().map(|bytes| Zeroizing::new(bytes.to_vec()));
    if let Some(bytes) = bytes {
        zeroize::Zeroize::zeroize(bytes);
    }
    // SAFETY: `pbData` came from DPAPI's LocalAlloc and is freed exactly once; nothing refers
    // to it afterwards.
    unsafe {
        LocalFree(output.pbData.cast());
    }
    key
}
