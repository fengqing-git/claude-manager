//! The environment Windows gives the programs a person starts, whatever this program's own is:
//! a background service keeps only a few variables.
#![allow(unsafe_code)]

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;

use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::environment_block::entries;
use crate::windows::security::owned;

pub(crate) fn user_environment() -> io::Result<Vec<(OsString, OsString)>> {
    let mut token = null_mut();
    // SAFETY: the pseudo handle is always valid, and token is writable.
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut token,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let token = owned(token)?;
    let mut block = null_mut();
    // SAFETY: block is writable and the token open; 0 leaves out this program's own variables.
    if unsafe { CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let block = Block(block);
    Ok(entries(block.units())
        .map(|(name, value)| (OsString::from_wide(name), OsString::from_wide(value)))
        .collect())
}

struct Block(*mut c_void);

impl Block {
    /// Every text, without the two zeros after the last.
    fn units(&self) -> &[u16] {
        let start = self.0.cast_const().cast::<u16>();
        let mut length = 0;
        // SAFETY: Windows ends the block with an empty text, so with two zeros in a row, and
        // nothing past them is read; the block lives as long as self.
        unsafe {
            while *start.add(length) != 0 || *start.add(length + 1) != 0 {
                length += 1;
            }
            std::slice::from_raw_parts(start, length)
        }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: made by CreateEnvironmentBlock, and freed only here.
        unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_what_every_program_of_the_person_needs() {
        let environment = user_environment().unwrap();
        for name in [
            "Path",
            "SystemRoot",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "TEMP",
        ] {
            assert!(
                environment
                    .iter()
                    .any(|(key, value)| key.eq_ignore_ascii_case(name) && !value.is_empty()),
                "{name}"
            );
        }
        assert!(
            environment
                .iter()
                .all(|(name, _)| !name.to_string_lossy().starts_with('='))
        );
    }
}
