#![allow(unsafe_code)]

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

#[link(name = "sandbox")]
unsafe extern "C" {
    fn sandbox_check(
        pid: libc::pid_t,
        operation: *const libc::c_char,
        filter: libc::c_int,
        ...
    ) -> libc::c_int;
}

#[derive(Debug, serde::Serialize)]
pub struct SandboxObservation {
    pub sandboxed: bool,
    pub unfiltered_network_outbound_denied: bool,
    pub unrelated_file_write_denied: bool,
}

/// Queries policy hints; socket and packet probes must verify actual network isolation.
pub fn observe_browser_sandbox(pid: u32, canary: &Path) -> io::Result<SandboxObservation> {
    let pid = i32::try_from(pid).map_err(io::Error::other)?;
    if pid <= 0 || !canary.is_absolute() || !canary.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid browser policy query",
        ));
    }
    let canary = canary.canonicalize()?;
    let canary = CString::new(canary.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: operations are static C strings, the pid is checked, and the canary is a live C string.
    let values = unsafe {
        [
            sandbox_check(pid, std::ptr::null(), 0),
            sandbox_check(pid, c"network-outbound".as_ptr(), 0),
            sandbox_check(pid, c"file-write-data".as_ptr(), 1, canary.as_ptr()),
        ]
    };
    if values.iter().any(|value| !matches!(value, 0 | 1)) {
        return Err(io::Error::other("browser policy is unavailable"));
    }
    Ok(SandboxObservation {
        sandboxed: values[0] == 1,
        unfiltered_network_outbound_denied: values[1] == 1,
        unrelated_file_write_denied: values[2] == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observes_own_policy_and_rejects_non_process_identifiers() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("canary"), b"").unwrap();
        observe_browser_sandbox(std::process::id(), &directory.path().join("canary")).unwrap();
        assert!(observe_browser_sandbox(0, &directory.path().join("canary")).is_err());
    }
}
