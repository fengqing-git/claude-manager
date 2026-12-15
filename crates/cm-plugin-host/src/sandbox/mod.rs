//! The operating system's sandbox, which holds even if a plugin gets past Wasmtime: no files of
//! the user, no network, no other programs, no keychain.
//!
//! - macOS: the host closes a Seatbelt profile around itself once it has read the `.cwasm`,
//!   before any of it becomes code.
//! - Windows: the host starts itself again inside an AppContainer of its own and a job object,
//!   passing the files it needs as handles, and waits for that copy (`windows/`).
//!
//! Elsewhere the host does not run plugins at all.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
pub(crate) mod windows;

use std::io;
use std::path::Path;

/// For `run`: from here on the process reaches nothing outside itself but the descriptors it
/// already has.
pub(crate) fn enter_run() -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::enter(&macos::Profile::Run)
    }
    #[cfg(windows)]
    {
        windows::inside()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err(unsupported())
    }
}

/// For `precompile`: as for `run`, and `partial` may become `out`.
pub(crate) fn enter_precompile(partial: &Path, out: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::enter(&macos::Profile::Precompile { partial, out })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (partial, out);
        enter_run()
    }
}

/// For `delete-sandbox`: what the sandbox keeps of the plugin `slug` between runs, gone. On
/// Windows that is its AppContainer profile; the Seatbelt profile of macOS keeps nothing.
pub(crate) fn delete(slug: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::delete(slug)
    }
    #[cfg(not(windows))]
    {
        let _ = slug;
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "plugins run only where the host has a sandbox: macOS and Windows",
    )
}
