//! Reads images only for a focused terminal's explicit paste command.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

use bytes::Bytes;
use cm_proto::ApiError;

pub(super) fn read() -> Result<Option<Bytes>, ApiError> {
    #[cfg(target_os = "macos")]
    return macos::read();
    #[cfg(windows)]
    return windows::read();
    #[cfg(not(any(target_os = "macos", windows)))]
    Ok(None)
}
