//! What UI Automation errors mean for Claude.

use windows::Win32::Foundation::{CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED_DNE};
use windows::Win32::UI::Accessibility::{
    UIA_E_ELEMENTNOTAVAILABLE, UIA_E_ELEMENTNOTENABLED, UIA_E_TIMEOUT,
};
use windows::core::{Error, HRESULT};

use super::TRANSACTION_TIMEOUT_MS;
use crate::platform::PlatformError;
use crate::platform::windows::error;

/// RPC_S_SERVER_UNAVAILABLE as an HRESULT: the app's process is gone.
const SERVER_UNAVAILABLE: HRESULT = HRESULT(0x8007_06BA_u32 as i32);

/// The element (or its whole app) no longer exists.
pub(super) fn is_gone(error: &Error) -> bool {
    let code = error.code();
    code.0 as u32 == UIA_E_ELEMENTNOTAVAILABLE
        || [
            CO_E_OBJNOTCONNECTED,
            RPC_E_DISCONNECTED,
            RPC_E_SERVER_DIED_DNE,
            SERVER_UNAVAILABLE,
        ]
        .contains(&code)
}

pub(super) fn is_timeout(error: &Error) -> bool {
    error.code().0 as u32 == UIA_E_TIMEOUT
}

/// `activity` failed with `error`; `element` is the number Claude used, if any.
pub(super) fn from_com(activity: &str, error: &Error, element: Option<u64>) -> PlatformError {
    if let Some(element) = element
        && is_gone(error)
    {
        return PlatformError::ElementGone(element);
    }
    if is_timeout(error) {
        return timed_out(activity);
    }
    if error.code().0 as u32 == UIA_E_ELEMENTNOTENABLED {
        return PlatformError::Failed(format!("{activity} failed: the element is disabled"));
    }
    error::failed(activity, error)
}

pub(super) fn timed_out(activity: &str) -> PlatformError {
    PlatformError::Failed(format!(
        "{activity} timed out: the app did not answer UI Automation within {} s, so it is \
         probably busy or hung; anything it was asked to do may still happen, so check with a \
         screenshot",
        TRANSACTION_TIMEOUT_MS / 1000
    ))
}
