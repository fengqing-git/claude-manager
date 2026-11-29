//! Per-monitor DPI awareness, so every Win32 call speaks physical pixels.

#![allow(unsafe_code)]

use std::sync::Once;

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// Must run before the process touches any window: Windows fixes the awareness then.
pub(super) fn become_dpi_aware() {
    static AWARE: Once = Once::new();
    AWARE.call_once(|| {
        // SAFETY: takes one of the predefined context values; no pointers.
        let result =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        match result {
            Ok(()) => {}
            // Already set, by a manifest or an earlier call.
            Err(error) if error.code() == E_ACCESSDENIED => {}
            Err(error) => {
                tracing::warn!(%error, "could not make the process per-monitor DPI aware");
            }
        }
    });
}
