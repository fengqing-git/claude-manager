//! The COM apartment the desktop thread works in.

#![allow(unsafe_code)]

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// Membership of the multithreaded apartment for as long as the value lives. UI Automation
/// clients belong in the MTA, and the desktop thread never pumps messages, which an STA
/// would need.
pub(super) struct Apartment {
    is_joined: bool,
}

impl Apartment {
    pub(super) fn join() -> Self {
        // SAFETY: the reserved pointer must be null; a success is balanced in `Drop` on this
        // same thread (the desktop holding the apartment is neither Send nor Sync).
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result.is_err() {
            // RPC_E_CHANGED_MODE: someone made this thread an STA first; COM still works.
            tracing::warn!(
                code = result.0,
                "COM was already set up differently on this thread"
            );
        }
        Self {
            is_joined: result.is_ok(),
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.is_joined {
            // SAFETY: balances the successful CoInitializeEx in `join`; the owner declares
            // this value last, so its COM objects are already released.
            unsafe { CoUninitialize() };
        }
    }
}
