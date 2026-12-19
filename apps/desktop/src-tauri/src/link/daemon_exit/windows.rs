//! Windows: a handle that may only query the daemon's process and wait for it. Held from the
//! connection on, it also keeps the process id from passing to another process before the exit
//! code is read; it closes with the watch.
#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};

use super::{Exit, Fate};

pub(super) struct Process(Option<OwnedHandle>);

impl Process {
    pub(super) fn open(pid: u32) -> Self {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: OpenProcess only reads its arguments.
        let raw = unsafe { OpenProcess(access, 0, pid) };
        if raw.is_null() {
            let error = io::Error::last_os_error();
            tracing::debug!(pid, %error, "could not open the background service's process");
            return Self(None);
        }
        // SAFETY: a handle just returned to this function and owned nowhere else.
        Self(Some(unsafe { OwnedHandle::from_raw_handle(raw) }))
    }

    /// Waits up to `wait` for the process to end; blocks.
    pub(super) fn fate(&self, wait: Duration) -> Fate {
        let Some(handle) = &self.0 else {
            return Fate::Unknown;
        };
        let raw = handle.as_raw_handle();
        let timeout = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: `raw` is a live handle with PROCESS_SYNCHRONIZE.
        match unsafe { WaitForSingleObject(raw, timeout) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Fate::Running,
            _ => return Fate::Unknown,
        }
        let mut code = 0;
        // SAFETY: `raw` is a live handle with PROCESS_QUERY_LIMITED_INFORMATION, and `code` is
        // writable.
        if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
            return Fate::Unknown;
        }
        Fate::Exited(Exit::Windows(code))
    }
}
