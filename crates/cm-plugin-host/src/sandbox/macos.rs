//! The Seatbelt profile of the host: nothing is allowed but what a process needs to go on
//! computing with what it already holds. Its standard input and output stay open; files,
//! sockets, Mach services (and with them the keychain), other processes, the computer's
//! identifiers and starting programs are refused.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char};
use std::io;
use std::path::Path;

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> libc::c_int;
    fn sandbox_free_error(errorbuf: *mut c_char);
}

pub(super) enum Profile<'a> {
    Run,
    /// Both paths canonical, as Seatbelt compares them.
    Precompile {
        partial: &'a Path,
        out: &'a Path,
    },
}

/// `deny default` leaves some reading open: other processes' information, the I/O Registry
/// (serial numbers among it), the hardware UUID and every sysctl. Those are closed by name; of
/// the sysctls only the hardware's and the system version stay, which Cranelift and the
/// standard library read.
const BASE: &str = r#"(version 1)
(deny default)
(deny process-info*)
(allow process-info* (target self))
(allow signal (target self))
(deny iokit-get-properties)
(deny darwin-notification-post)
(deny syscall-unix (syscall-number SYS_gethostuuid))
(deny sysctl-read)
(allow sysctl-read
  (sysctl-name-prefix "hw.")
  (sysctl-name "kern.osrelease")
  (sysctl-name "kern.ostype")
  (sysctl-name "kern.osversion")
  (sysctl-name "kern.osproductversion"))
(allow dynamic-code-generation)
"#;

impl Profile<'_> {
    fn text(&self) -> io::Result<CString> {
        let mut text = BASE.to_owned();
        if let Self::Precompile { partial, out } = self {
            text.push_str(&format!(
                "(allow file-write* (literal \"{}\") (literal \"{}\"))\n",
                quoted(partial)?,
                quoted(out)?
            ));
        }
        CString::new(text).map_err(io::Error::other)
    }
}

fn quoted(path: &Path) -> io::Result<String> {
    Ok(path
        .to_str()
        .filter(|path| path.starts_with('/') && !path.chars().any(char::is_control))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "a path the sandbox cannot name",
            )
        })?
        .replace('\\', "\\\\")
        .replace('"', "\\\""))
}

/// Applies the profile to this process for the rest of its life.
pub(super) fn enter(profile: &Profile<'_>) -> io::Result<()> {
    apply(&profile.text()?)
}

fn apply(profile: &CStr) -> io::Result<()> {
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `profile` is NUL-terminated and `error` is valid for the out-pointer write.
    let result = unsafe { sandbox_init(profile.as_ptr(), 0, &raw mut error) };
    if result == 0 {
        return Ok(());
    }
    let message = if error.is_null() {
        "the sandbox was refused".to_owned()
    } else {
        // SAFETY: on failure `error` is a NUL-terminated string owned by the sandbox library.
        let text = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `error` came from `sandbox_init` and is freed exactly once.
        unsafe { sandbox_free_error(error) };
        text
    };
    Err(io::Error::other(message))
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
