//! Every processor's time on Windows, in 100 ns units: `GetSystemTimes`, whose kernel time
//! includes the idle time.
#![allow(unsafe_code)]

use std::io;

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Threading::GetSystemTimes;

use super::CpuTimes;

pub(super) fn cpu_times() -> io::Result<CpuTimes> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: three writable FILETIMEs live across the call.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let total = ticks(kernel).saturating_add(ticks(user));
    Ok(CpuTimes {
        busy: total.saturating_sub(ticks(idle)),
        total,
    })
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}
