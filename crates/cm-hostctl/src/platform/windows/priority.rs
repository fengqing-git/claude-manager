//! Builds and test suites run below normal priority, so this PC stays responsive.

#![allow(unsafe_code)]

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, SetPriorityClass};

/// Puts a started command below normal priority; what it starts afterwards inherits it.
pub(crate) fn lower_priority(child: &tokio::process::Child) -> windows::core::Result<()> {
    // No handle: it has already been waited for, so there is nothing left to lower.
    let Some(handle) = child.raw_handle() else {
        return Ok(());
    };
    // SAFETY: tokio keeps the process handle open while `child` is borrowed, and the handle
    // from process creation has PROCESS_SET_INFORMATION.
    unsafe { SetPriorityClass(HANDLE(handle), BELOW_NORMAL_PRIORITY_CLASS) }
}
