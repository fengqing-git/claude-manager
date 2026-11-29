//! What a recorded process costs this PC right now, as Task Manager counts it: the processor
//! time it used so far and its private working set. Needs only
//! `PROCESS_QUERY_LIMITED_INFORMATION`, which the runtime service grants on QEMU.
#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, FILETIME, HANDLE};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::ProcessIdentity;
use crate::windows::security::owned;

/// One reading of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessUsage {
    /// User and kernel time it used since it started, on all its threads.
    pub cpu_time: Duration,
    /// Its private working set in bytes, Task Manager's "Memory" column.
    pub memory: u64,
}

/// The reading of `identity`; `None` once it exited or its pid belongs to another program.
pub fn process_usage(identity: &ProcessIdentity) -> io::Result<Option<ProcessUsage>> {
    // SAFETY: query-only access does not change the target process.
    let process =
        match owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, identity.pid) }) {
            Ok(process) => process,
            Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
    let handle = process.as_raw_handle();
    // The open handle pins the process, so once it is the recorded one the figures are its own.
    let is_same = crate::process::identity(handle, identity.pid)?
        .is_some_and(|current| current.is_same_process(identity));
    if !is_same {
        return Ok(None);
    }
    Ok(Some(ProcessUsage {
        cpu_time: cpu_time(handle)?,
        memory: memory(handle)?,
    }))
}

fn cpu_time(process: HANDLE) -> io::Result<Duration> {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: four initialized outputs are live for the query and the handle is held.
    if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let hundreds = filetime_ticks(kernel).saturating_add(filetime_ticks(user));
    Ok(Duration::from_nanos(hundreds.saturating_mul(100)))
}

fn filetime_ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// The private working set; the whole working set where Windows does not report that.
/// Never the commit charge, which stays at the guest's full memory size.
fn memory(process: HANDLE) -> io::Result<u64> {
    let mut extended = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: `extended` is writable and as large as its `cb` says.
    if unsafe { K32GetProcessMemoryInfo(process, (&raw mut extended).cast(), extended.cb) } != 0
        && extended.PrivateWorkingSetSize != 0
    {
        return Ok(extended.PrivateWorkingSetSize as u64);
    }
    let mut basic = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: `basic` is writable and as large as its `cb` says.
    if unsafe { K32GetProcessMemoryInfo(process, &raw mut basic, basic.cb) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(basic.WorkingSetSize as u64)
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use super::*;

    #[test]
    fn hundreds_of_nanoseconds_add_up() {
        let time = FILETIME {
            dwLowDateTime: 10_000_000,
            dwHighDateTime: 0,
        };
        assert_eq!(filetime_ticks(time), 10_000_000);
        let high = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 1,
        };
        assert_eq!(filetime_ticks(high), 1 << 32);
    }

    #[test]
    fn this_process_uses_the_time_it_spins() {
        let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
        let before = process_usage(&me).unwrap().unwrap();
        let started = Instant::now();
        let mut spins = 0u64;
        while started.elapsed() < Duration::from_millis(300) {
            spins = std::hint::black_box(spins.wrapping_add(1));
        }
        let after = process_usage(&me).unwrap().unwrap();
        assert!(
            after.cpu_time >= before.cpu_time + Duration::from_millis(150),
            "{before:?} -> {after:?}"
        );
        assert!(after.memory > 0);
    }

    #[test]
    fn an_ended_or_reused_process_has_no_reading() {
        let system = crate::command_prompt().unwrap();
        let mut child = crate::spawn_std_child(
            Command::new(system.with_file_name("ping.exe"))
                .args(["-n", "60", "127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .unwrap();
        let identity = ProcessIdentity::of(child.id()).unwrap().unwrap();
        assert!(process_usage(&identity).unwrap().unwrap().memory > 0);
        let impostor = ProcessIdentity {
            start_time_us: identity.start_time_us - 1,
            ..identity.clone()
        };
        assert_eq!(process_usage(&impostor).unwrap(), None);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(process_usage(&identity).unwrap(), None);
    }
}
