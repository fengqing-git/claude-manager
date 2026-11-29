//! The operating system and the two privacy permissions this desktop depends on.
//!
//! Permissions are only ever checked here, never requested: a prompt from a background
//! helper would pop up in front of the user with no context. The App explains and opens
//! System Settings instead.

#![allow(unsafe_code)]

use std::ffi::CStr;

use objc2_application_services::AXIsProcessTrusted;
use objc2_core_graphics::CGPreflightScreenCaptureAccess;
use objc2_foundation::NSProcessInfo;

use super::super::{Permission, Permissions, PlatformError, SystemInfo};

pub(super) fn info() -> SystemInfo {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    SystemInfo {
        os: os_name(
            version.majorVersion,
            version.minorVersion,
            version.patchVersion,
        ),
        machine: machine(),
    }
}

pub(super) fn permissions() -> Permissions {
    Permissions {
        screen_recording: Some(has_screen_recording()),
        accessibility: Some(has_accessibility()),
    }
}

pub(super) fn has_accessibility() -> bool {
    // SAFETY: AXIsProcessTrusted takes no arguments and only reads the process's TCC state.
    unsafe { AXIsProcessTrusted() }
}

pub(super) fn has_screen_recording() -> bool {
    CGPreflightScreenCaptureAccess()
}

pub(super) fn require_accessibility() -> Result<(), PlatformError> {
    if has_accessibility() {
        Ok(())
    } else {
        Err(PlatformError::PermissionDenied(Permission::Accessibility))
    }
}

pub(super) fn require_screen_recording() -> Result<(), PlatformError> {
    if has_screen_recording() {
        Ok(())
    } else {
        Err(PlatformError::PermissionDenied(Permission::ScreenRecording))
    }
}

fn os_name(major: isize, minor: isize, patch: isize) -> String {
    if patch > 0 {
        format!("macOS {major}.{minor}.{patch}")
    } else {
        format!("macOS {major}.{minor}")
    }
}

/// The hardware architecture as the kernel reports it, e.g. `arm64`.
fn machine() -> String {
    let mut name = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    // SAFETY: uname fills the struct it is given, which is valid for writes.
    if unsafe { libc::uname(name.as_mut_ptr()) } != 0 {
        return std::env::consts::ARCH.to_owned();
    }
    // SAFETY: uname succeeded, so every field holds a NUL-terminated string.
    let name = unsafe { name.assume_init() };
    // SAFETY: `machine` is NUL-terminated within its fixed-size buffer (see above).
    let machine = unsafe { CStr::from_ptr(name.machine.as_ptr()) };
    machine.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_version_without_a_zero_patch() {
        assert_eq!(os_name(27, 0, 0), "macOS 27.0");
        assert_eq!(os_name(15, 1, 1), "macOS 15.1.1");
    }
}
