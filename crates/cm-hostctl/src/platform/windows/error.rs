//! Turning Win32 failures into answers Claude can act on.

use windows::core::Error;

use crate::platform::PlatformError;

/// `activity` (e.g. "listing windows") failed with `error`.
pub(super) fn failed(activity: &str, error: &Error) -> PlatformError {
    PlatformError::Failed(format!("{activity} failed: {error}"))
}

/// The thread's last Win32 error, for APIs that report failure through a BOOL or a null
/// handle without a `Result`.
pub(super) fn last_error(activity: &str) -> PlatformError {
    failed(activity, &Error::from_thread())
}
