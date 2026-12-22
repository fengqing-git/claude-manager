//! Keys and text values in the registry, and expanding the variables in them.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::Registry::{
    HKEY, REG_EXPAND_SZ, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW,
    RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

use crate::windows::security::wide;

/// The longest name of a key, in UTF-16 units.
const MAX_KEY_NAME: usize = 255;
/// Larger values are never read.
const MAX_VALUE_BYTES: u32 = 1024 * 1024;
/// The most `ExpandEnvironmentStringsW` handles, in UTF-16 units.
const MAX_EXPANDED_LEN: usize = 32 * 1024;

/// An open registry key, closed on drop.
pub(crate) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by RegOpenKeyExW and is closed only here.
        unsafe { RegCloseKey(self.0) };
    }
}

/// A value's type and its data as UTF-16 units, without the terminating NULs.
pub(crate) struct Value {
    pub(crate) kind: REG_VALUE_TYPE,
    data: Vec<u16>,
}

impl Value {
    pub(crate) fn is_text(&self) -> bool {
        matches!(self.kind, REG_SZ | REG_EXPAND_SZ)
    }

    /// How long the text is, in UTF-16 units.
    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    /// The text exactly as stored; an error when it is not valid UTF-16 or holds a NUL that
    /// would hide the rest from every reader.
    pub(crate) fn text(&self) -> io::Result<String> {
        if self.data.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the registry value contains a NUL character",
            ));
        }
        String::from_utf16(&self.data)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// The text as programs read it: up to the first NUL.
    pub(crate) fn lossy_text(&self) -> String {
        let end = self
            .data
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(self.data.len());
        String::from_utf16_lossy(&self.data[..end])
    }
}

impl Key {
    pub(crate) fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> io::Result<Self> {
        let path = wide(OsStr::new(path))?;
        let mut key = null_mut();
        // SAFETY: path is NUL-terminated and outlives the call; key receives a handle that
        // the returned Key owns.
        status(unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut key) })?;
        Ok(Self(key))
    }

    /// The names of the keys right below this one.
    pub(crate) fn subkeys(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        loop {
            let mut name = [0u16; MAX_KEY_NAME + 1];
            let mut length = name.len() as u32;
            // SAFETY: name has `length` writable units, and the outputs left out are optional.
            let result = unsafe {
                RegEnumKeyExW(
                    self.0,
                    names.len() as u32,
                    name.as_mut_ptr(),
                    &mut length,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if result == ERROR_NO_MORE_ITEMS {
                return Ok(names);
            }
            status(result)?;
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
    }

    /// The value `name`, or `None` when there is none. A value larger than 1 MiB is an error
    /// of kind `FileTooLarge`.
    pub(crate) fn value(&self, name: &str) -> io::Result<Option<Value>> {
        let name = wide(OsStr::new(name))?;
        // The value can grow between asking for its size and reading it.
        for _ in 0..4 {
            let mut kind = 0;
            let mut size = 0;
            // SAFETY: a size query without a data buffer; name is NUL-terminated and the
            // outputs are writable.
            let result = unsafe {
                RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    null(),
                    &mut kind,
                    null_mut(),
                    &mut size,
                )
            };
            match result {
                ERROR_SUCCESS => {}
                ERROR_FILE_NOT_FOUND => return Ok(None),
                error => return Err(win32_error(error)),
            }
            if size > MAX_VALUE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "the registry value is larger than 1 MiB",
                ));
            }
            let mut data = vec![0u16; (size as usize).div_ceil(2)];
            let mut read = size;
            // SAFETY: data has at least `read` writable bytes, and u16 alignment suits any
            // value type that is read as text.
            let result = unsafe {
                RegQueryValueExW(
                    self.0,
                    name.as_ptr(),
                    null(),
                    &mut kind,
                    data.as_mut_ptr().cast(),
                    &mut read,
                )
            };
            match result {
                ERROR_SUCCESS => {
                    data.truncate((read as usize).div_ceil(2));
                    while data.last() == Some(&0) {
                        data.pop();
                    }
                    return Ok(Some(Value { kind, data }));
                }
                ERROR_MORE_DATA => {}
                ERROR_FILE_NOT_FOUND => return Ok(None),
                error => return Err(win32_error(error)),
            }
        }
        Err(io::Error::other("the registry value kept changing"))
    }

    /// Stores `text` as the value `name` of type `kind`, which must be a text type.
    pub(crate) fn set_text(&self, name: &str, kind: REG_VALUE_TYPE, text: &str) -> io::Result<()> {
        let name = wide(OsStr::new(name))?;
        let mut data: Vec<u16> = text.encode_utf16().collect();
        if data.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "text for the registry contains a NUL character",
            ));
        }
        data.push(0);
        let size = u32::try_from(data.len() * 2)
            .ok()
            .filter(|&size| size <= MAX_VALUE_BYTES)
            .ok_or_else(|| io::Error::from(io::ErrorKind::FileTooLarge))?;
        // SAFETY: name is NUL-terminated; data holds `size` readable bytes ending in a NUL,
        // as text types require.
        status(unsafe {
            RegSetValueExW(self.0, name.as_ptr(), 0, kind, data.as_ptr().cast(), size)
        })
    }

    pub(crate) fn delete_value(&self, name: &str) -> io::Result<()> {
        let name = wide(OsStr::new(name))?;
        // SAFETY: name is NUL-terminated and outlives the call.
        status(unsafe { RegDeleteValueW(self.0, name.as_ptr()) })
    }
}

/// `text` with its `%NAME%` variables replaced from this process's environment.
pub(crate) fn expand(text: &str) -> io::Result<String> {
    let source = wide(OsStr::new(text))?;
    let mut buffer = vec![0u16; source.len().max(256)];
    for _ in 0..4 {
        // SAFETY: source is NUL-terminated; buffer has buffer.len() writable units.
        let needed = unsafe {
            ExpandEnvironmentStringsW(source.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
        } as usize;
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        if needed <= buffer.len() {
            // `needed` counts the terminating NUL.
            buffer.truncate(needed - 1);
            return String::from_utf16(&buffer)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
        }
        if needed > MAX_EXPANDED_LEN {
            break;
        }
        buffer.resize(needed, 0);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "the expanded text is too long",
    ))
}

fn status(code: WIN32_ERROR) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(win32_error(code))
    }
}

fn win32_error(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_variables_from_the_environment() {
        let root = std::env::var("SystemRoot").unwrap();
        assert_eq!(
            expand(r"%SystemRoot%\system32;C:\x").unwrap(),
            format!(r"{root}\system32;C:\x")
        );
        assert_eq!(
            expand("%CM_SURELY_UNDEFINED_VARIABLE%").unwrap(),
            "%CM_SURELY_UNDEFINED_VARIABLE%"
        );
        assert_eq!(expand("").unwrap(), "");
    }

    #[test]
    fn lists_the_keys_right_below_one() {
        use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS};
        let key = Key::open(HKEY_LOCAL_MACHINE, "SOFTWARE", KEY_ENUMERATE_SUB_KEYS).unwrap();
        let names = key.subkeys().unwrap();
        assert!(names.iter().any(|name| name == "Microsoft"), "{names:?}");
        assert!(!names.iter().any(|name| name.contains('\\')), "{names:?}");
    }

    #[test]
    fn reads_text_values_and_reports_missing_ones() {
        use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ};
        let key = Key::open(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            KEY_READ,
        )
        .unwrap();
        let path = key.value("Path").unwrap().unwrap();
        assert!(path.is_text());
        assert!(path.lossy_text().contains(';'));
        assert!(key.value("CmSurelyMissingValue").unwrap().is_none());
    }
}
