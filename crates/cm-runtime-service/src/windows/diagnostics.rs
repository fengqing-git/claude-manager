#![allow(unsafe_code)]

use std::io;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::Instant;

use crate::startup_diagnostics::{RateLimit, message, should_report};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::EventLog::{
    DeregisterEventSource, EVENTLOG_ERROR_TYPE, EVENTLOG_INFORMATION_TYPE, EVENTLOG_WARNING_TYPE,
    REPORT_EVENT_TYPE, RegisterEventSourceW, ReportEventW,
};

struct EventSource(HANDLE);

impl Drop for EventSource {
    fn drop(&mut self) {
        // SAFETY: this handle was returned by RegisterEventSourceW and is owned here.
        unsafe { DeregisterEventSource(self.0) };
    }
}

pub(super) fn service_failure(error: &io::Error) {
    report(1001, "Runtime service failed", error);
}

pub(super) fn startup_failure(error: &io::Error) {
    static LIMIT: Mutex<RateLimit> = Mutex::new(RateLimit::new());
    if !should_report(error)
        || !LIMIT
            .lock()
            .is_ok_and(|mut limit| limit.allow(Instant::now()))
    {
        return;
    }
    report(1002, "Runtime guest start failed", error);
}

/// A private file the service could not remove; the error carries no path or account.
pub(super) fn cleanup_failure(what: &str, error: &io::Error) {
    report(1003, &format!("Runtime could not remove the {what}"), error);
}

/// The Linux guest started, but Windows may still throttle it; the error names no account.
/// A warning: the guest runs, only slower. Limited like start failures, since every start of
/// every account tries again.
pub(super) fn full_speed_failure(error: &io::Error) {
    static LIMIT: Mutex<RateLimit> = Mutex::new(RateLimit::new());
    if !LIMIT
        .lock()
        .is_ok_and(|mut limit| limit.allow(Instant::now()))
    {
        return;
    }
    report_as(
        EVENTLOG_WARNING_TYPE,
        1006,
        "Runtime could not exempt the Linux guest from power throttling",
        error,
    );
}

/// Whether Linux guests get `kernel-irqchip=on`, logged once per process with the fixed reason.
pub(super) fn kernel_irqchip(on: bool, reason: &str) {
    report_as(
        EVENTLOG_INFORMATION_TYPE,
        1007,
        if on {
            "Runtime starts Linux guests with kernel-irqchip=on"
        } else {
            "Runtime starts Linux guests without kernel-irqchip=on"
        },
        &io::Error::other(reason),
    );
}

/// A start with `kernel-irqchip=on` failed and Linux started without it; `reason` holds only
/// QEMU's last stderr line, which names no account.
pub(super) fn kernel_irqchip_fallback(reason: &str) {
    report_as(
        EVENTLOG_WARNING_TYPE,
        1008,
        "Runtime stopped using kernel-irqchip=on",
        &io::Error::other(reason),
    );
}

/// The first start's stderr could not be sent to the client; the start went on. Limited like
/// start failures.
pub(super) fn earlier_stderr_failure(error: &io::Error) {
    static LIMIT: Mutex<RateLimit> = Mutex::new(RateLimit::new());
    if !LIMIT
        .lock()
        .is_ok_and(|mut limit| limit.allow(Instant::now()))
    {
        return;
    }
    report_as(
        EVENTLOG_WARNING_TYPE,
        1009,
        "Runtime could not send the stderr of a failed kernel-irqchip start",
        error,
    );
}

/// A test build was started with its helper switch; release builds never have this.
#[cfg(feature = "helper-test")]
pub(super) fn helper_test_forced(marker: &str) {
    report(
        1005,
        &format!("Runtime {marker}"),
        &io::Error::other("local accounts run through the Linux helper account path"),
    );
}

/// A Linux helper account uninstalling had to keep, by a fixed reason code; neither the code
/// nor the error names an account or a SID.
pub(super) fn helper_removal_failure(reason: &'static str, error: &io::Error) {
    report(
        1004,
        &format!("Runtime kept a Linux helper account ({reason})"),
        error,
    );
}

fn report(event_id: u32, prefix: &str, error: &io::Error) {
    report_as(EVENTLOG_ERROR_TYPE, event_id, prefix, error);
}

fn report_as(kind: REPORT_EVENT_TYPE, event_id: u32, prefix: &str, error: &io::Error) {
    let source = crate::protocol::SERVICE
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    // SAFETY: the fixed terminated source name remains live; null selects the local event log.
    let handle = unsafe { RegisterEventSourceW(null(), source.as_ptr()) };
    if handle.is_null() {
        return;
    }
    let source = EventSource(handle);
    let message = message(prefix, error)
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let strings = [message.as_ptr()];
    // SAFETY: one terminated insertion string stays live; no user SID or raw data is collected.
    unsafe {
        ReportEventW(
            source.0,
            kind,
            0,
            event_id,
            null_mut(),
            strings.len() as u16,
            0,
            strings.as_ptr(),
            null(),
        )
    };
}
