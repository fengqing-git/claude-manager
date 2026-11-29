#![allow(unsafe_code)]

//! Owned registry keys in the 64-bit view, with the few value types the service writes.

use std::ffi::OsStr;
use std::io;
use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_REGISTRY_KEY};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, DACL_SECURITY_INFORMATION, GetAce, GetLengthSid,
    OWNER_SECURITY_INFORMATION,
};
use windows_sys::Win32::System::Registry::*;

use super::{files::wide, identity::sid_text, permissions::Descriptor};
use crate::helper_account_policy::KeyAce;

pub(super) const MACHINE: HKEY = HKEY_LOCAL_MACHINE;
/// Longest value name read back; SIDs need far less.
const MAX_VALUE_NAME: usize = 256;
const MAX_VALUES: u32 = 4096;

pub(super) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this key was opened or created here and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(status: u32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

impl Key {
    /// `path` below `parent`, or `None` when it doesn't exist.
    pub(super) fn open(parent: HKEY, path: &str, access: u32) -> io::Result<Option<Self>> {
        let path = wide(OsStr::new(path))?;
        let mut key = null_mut();
        // SAFETY: the terminated path and output stay live; the 64-bit view is fixed.
        let status =
            unsafe { RegOpenKeyExW(parent, path.as_ptr(), 0, access | KEY_WOW64_64KEY, &mut key) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        Ok(Some(Self(key)))
    }

    /// The key `name` below `parent` itself, never the target of a registry link: a link is
    /// refused. `None` when it doesn't exist.
    pub(super) fn open_unlinked(parent: HKEY, name: &str, access: u32) -> io::Result<Option<Self>> {
        let name = wide(OsStr::new(name))?;
        let mut key = null_mut();
        // SAFETY: the terminated name and output stay live; OPEN_LINK opens a link key itself.
        let status = unsafe {
            RegOpenKeyExW(
                parent,
                name.as_ptr(),
                REG_OPTION_OPEN_LINK,
                access | KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        let key = Self(key);
        if key.is_link()? {
            return Err(invalid("registry key is a link"));
        }
        Ok(Some(key))
    }

    fn is_link(&self) -> io::Result<bool> {
        let name = wide(OsStr::new("SymbolicLinkValue"))?;
        let mut kind = 0;
        // SAFETY: only the value's type is read; no data buffer is passed.
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null(),
                &mut kind,
                null_mut(),
                null_mut(),
            )
        };
        match status {
            0 | ERROR_MORE_DATA => Ok(kind == REG_LINK),
            ERROR_FILE_NOT_FOUND => Ok(false),
            _ => Err(io::Error::from_raw_os_error(status as i32)),
        }
    }

    /// Creates or opens `path`. `security` applies only to a key this call creates, so callers
    /// that rely on it check the key afterwards.
    pub(super) fn create(
        parent: HKEY,
        path: &str,
        access: u32,
        security: Option<&Descriptor>,
    ) -> io::Result<Self> {
        let path = wide(OsStr::new(path))?;
        let attributes = security.map(Descriptor::attributes);
        let mut key = null_mut();
        let mut disposition = 0;
        // SAFETY: the path, optional descriptor and outputs stay live for the call.
        let status = unsafe {
            RegCreateKeyExW(
                parent,
                path.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                access | KEY_WOW64_64KEY,
                attributes.as_ref().map_or(null(), std::ptr::from_ref),
                &mut key,
                &mut disposition,
            )
        };
        check(status)?;
        Ok(Self(key))
    }

    pub(super) fn raw(&self) -> HKEY {
        self.0
    }

    pub(super) fn set_string(
        &self,
        name: &str,
        value: &str,
        kind: REG_VALUE_TYPE,
    ) -> io::Result<()> {
        let name = wide(OsStr::new(name))?;
        let value = wide(OsStr::new(value))?;
        let bytes = u32::try_from(value.len() * size_of::<u16>()).map_err(io::Error::other)?;
        // SAFETY: the terminated name and value stay live; `bytes` covers the value and its NUL.
        check(unsafe {
            RegSetValueExW(self.0, name.as_ptr(), 0, kind, value.as_ptr().cast(), bytes)
        })
    }

    pub(super) fn set_dword(&self, name: &str, value: u32) -> io::Result<()> {
        let name = wide(OsStr::new(name))?;
        // SAFETY: the terminated name and the four value bytes stay live for the call.
        check(unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                REG_DWORD,
                (&value as *const u32).cast(),
                size_of::<u32>() as u32,
            )
        })
    }

    /// A `REG_SZ` value of at most `limit` characters, or `None` when there is none.
    pub(super) fn string(&self, name: &str, limit: usize) -> io::Result<Option<String>> {
        let name = wide(OsStr::new(name))?;
        let mut buffer = vec![0u16; limit + 1];
        let mut bytes = u32::try_from(buffer.len() * size_of::<u16>()).map_err(io::Error::other)?;
        let mut kind = 0;
        // SAFETY: the buffer holds `bytes` writable bytes; the name is terminated.
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null(),
                &mut kind,
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status == ERROR_MORE_DATA {
            return Err(invalid("registry value exceeds limit"));
        }
        check(status)?;
        if kind != REG_SZ || !(bytes as usize).is_multiple_of(size_of::<u16>()) {
            return Err(invalid("registry value has an unexpected type"));
        }
        let units = &buffer[..bytes as usize / size_of::<u16>()];
        let end = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units.len());
        String::from_utf16(&units[..end])
            .map(Some)
            .map_err(|_| invalid("registry value is not text"))
    }

    pub(super) fn delete_value(&self, name: &str) -> io::Result<()> {
        let name = wide(OsStr::new(name))?;
        // SAFETY: the terminated name stays live for the call.
        let status = unsafe { RegDeleteValueW(self.0, name.as_ptr()) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(status)
    }

    /// The names of this key's values; longer names than any SID are skipped.
    pub(super) fn value_names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for index in 0..MAX_VALUES {
            let mut buffer = [0u16; MAX_VALUE_NAME + 1];
            let mut length = buffer.len() as u32;
            // SAFETY: the name buffer holds `length` characters; data outputs are not requested.
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if status == ERROR_NO_MORE_ITEMS {
                return Ok(names);
            }
            if status == ERROR_MORE_DATA {
                continue;
            }
            check(status)?;
            let name = buffer
                .get(..length as usize)
                .ok_or_else(|| invalid("registry value name exceeds limit"))?;
            if let Ok(name) = String::from_utf16(name) {
                names.push(name);
            }
        }
        Err(invalid("registry key holds too many values"))
    }

    /// Whether the key holds no values and no subkeys.
    pub(super) fn is_empty(&self) -> io::Result<bool> {
        let (mut keys, mut values) = (0u32, 0u32);
        // SAFETY: only the two counts are requested; every other output is null.
        let status = unsafe {
            RegQueryInfoKeyW(
                self.0,
                null_mut(),
                null_mut(),
                null(),
                &mut keys,
                null_mut(),
                null_mut(),
                &mut values,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        check(status)?;
        Ok(keys == 0 && values == 0)
    }

    /// The key's owner and DACL entries; an ACE of a kind this doesn't read fails closed.
    pub(super) fn security(&self) -> io::Result<(String, Vec<KeyAce>)> {
        let mut owner = null_mut();
        let mut acl = null_mut();
        let mut descriptor = null_mut();
        // SAFETY: the key was opened with READ_CONTROL; each output stays live for the query.
        let status = unsafe {
            GetSecurityInfo(
                self.0,
                SE_REGISTRY_KEY,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut acl,
                null_mut(),
                &mut descriptor,
            )
        };
        check(status)?;
        let _descriptor = Descriptor(descriptor);
        if acl.is_null() {
            return Err(invalid("registry key has no DACL"));
        }
        // SAFETY: GetSecurityInfo returned this live ACL inside the descriptor.
        let count = unsafe { (*acl).AceCount };
        let mut entries = Vec::with_capacity(usize::from(count));
        for index in 0..count {
            let mut entry = null_mut();
            // SAFETY: the index is below the live ACL's count.
            if unsafe { GetAce(acl, u32::from(index), &mut entry) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: GetAce returned an ACE that starts with its header.
            let header = unsafe { &*entry.cast::<ACE_HEADER>() };
            // Allowed (0) and denied (1) ACEs share the ACCESS_ALLOWED_ACE layout.
            if header.AceType > 1 || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>() {
                return Err(invalid("registry key has an unexpected ACE"));
            }
            // SAFETY: the checked type and size cover the mask and the SID's start.
            let allowed = unsafe { &*entry.cast::<ACCESS_ALLOWED_ACE>() };
            let sid = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
            // SAFETY: the SID lies inside the ACE Windows returned.
            let sid_bytes = unsafe { GetLengthSid(sid) } as usize;
            if offset_of!(ACCESS_ALLOWED_ACE, SidStart) + sid_bytes > usize::from(header.AceSize) {
                return Err(invalid("registry key has a truncated SID"));
            }
            entries.push(KeyAce {
                kind: header.AceType,
                sid: sid_text(sid)?,
                mask: allowed.Mask,
            });
        }
        Ok((sid_text(owner)?, entries))
    }
}

/// Deletes the key at `path`, which must have no subkeys; a missing key is fine.
pub(super) fn delete_key(parent: HKEY, path: &str) -> io::Result<()> {
    let path = wide(OsStr::new(path))?;
    // SAFETY: the terminated path stays live; only this one key is deleted.
    let status = unsafe { RegDeleteKeyExW(parent, path.as_ptr(), KEY_WOW64_64KEY, 0) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
