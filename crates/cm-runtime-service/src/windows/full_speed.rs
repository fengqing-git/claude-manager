#![allow(unsafe_code)]
//! The Linux guest runs at full speed. QEMU has no window, so Windows treats it as background
//! work and may throttle it (EcoQoS), which on hybrid CPUs also keeps it on efficiency cores,
//! several times slower for the guest (docs/windows/BUILD.md). The owner chose full speed
//! whenever an account's Linux runs; priority class and CPU sets stay Windows' choice.

use std::io;
use std::mem::size_of;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetProcessInformation,
};

/// Execution-speed throttling managed by the process, and off.
fn state() -> PROCESS_POWER_THROTTLING_STATE {
    PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    }
}

/// Opts `process` (a handle with `PROCESS_SET_INFORMATION`) out of execution-speed throttling.
pub(super) fn apply(process: HANDLE) -> io::Result<()> {
    let state = state();
    // SAFETY: the caller's live process handle and the sized state outlive the call.
    let done = unsafe {
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessInformation};

    use super::*;

    #[test]
    fn asks_for_execution_speed_throttling_to_be_off() {
        let state = state();
        assert_eq!(state.Version, PROCESS_POWER_THROTTLING_CURRENT_VERSION);
        assert_eq!(state.ControlMask, PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
        assert_eq!(state.StateMask, 0);
    }

    /// The Windows build from the registry: the version calls report what a program's manifest
    /// claims to support, and a test program has none.
    fn windows_build() -> u32 {
        use windows_sys::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
        };

        let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "CurrentBuildNumber\0".encode_utf16().collect();
        let mut buffer = [0_u16; 32];
        let mut size = size_of::<[u16; 32]>() as u32;
        // SAFETY: both names are terminated and the buffer holds the size given.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        assert_eq!(status, 0, "reading the Windows build");
        let length = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buffer[..length]).parse().unwrap()
    }

    /// Windows 11 (build 22000 on) reads the state back; Windows 10 sets it but may not have
    /// the query, which is not what is tested here.
    #[test]
    fn a_process_reads_back_as_unthrottled() {
        // SAFETY: the pseudo handle of this process needs no closing.
        let process = unsafe { GetCurrentProcess() };
        apply(process).unwrap();
        let mut read = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: 0,
            StateMask: 0,
        };
        // SAFETY: the pseudo handle and the sized state outlive the call.
        let done = unsafe {
            GetProcessInformation(
                process,
                ProcessPowerThrottling,
                (&raw mut read).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        if done == 0 {
            let error = io::Error::last_os_error();
            // ERROR_INVALID_PARAMETER or ERROR_NOT_SUPPORTED: Windows 10 has no query for it.
            let build = windows_build();
            assert!(
                build < 22_000 && matches!(error.raw_os_error(), Some(87 | 50)),
                "build {build}: {error}"
            );
            eprintln!("skipped: Windows build {build} cannot read the power throttling state back");
            return;
        }
        assert_eq!(read.ControlMask, PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
        assert_eq!(read.StateMask, 0);
    }
}
