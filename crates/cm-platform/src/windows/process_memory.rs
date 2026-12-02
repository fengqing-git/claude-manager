//! How much memory this computer has and how much the processes of a job use, for the limits the
//! daemon keeps on the programs it starts.
#![allow(unsafe_code)]

use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, HANDLE, STATUS_INFO_LENGTH_MISMATCH, STILL_ACTIVE, UNICODE_STRING,
};
use windows_sys::Win32::System::JobObjects::{
    IsProcessInJob, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
    QueryInformationJobObject,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
};

use crate::windows::{jobs, security::owned};

/// More processes than any one browser runs; a larger job is reported as an error.
const MAX_JOB_PROCESSES: usize = 1024;
/// Chromium's longest command lines are a few KiB.
const MAX_COMMAND_LINE: u32 = 64 * 1024;

/// The installed memory in bytes.
pub fn physical_memory_bytes() -> io::Result<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and carries the length the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullTotalPhys)
}

/// Memory this computer can hand out now without paging anything out: free and standby pages.
pub fn available_memory_bytes() -> io::Result<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and carries the length the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullAvailPhys)
}

/// A process in the job of a program started with `spawn_std_child_with_handles`, held open so
/// a reused process ID never reaches another program.
#[derive(Debug)]
pub struct JobProcess {
    pid: u32,
    process: OwnedHandle,
}

/// The processes now in the job of the program started as `owner`; empty once it is gone.
pub fn job_processes(owner: u32) -> io::Result<Vec<JobProcess>> {
    jobs::with_job(owner, list).unwrap_or_else(|| Ok(Vec::new()))
}

fn list(job: HANDLE) -> io::Result<Vec<JobProcess>> {
    let offset = offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
    let mut buffer = vec![0usize; offset + MAX_JOB_PROCESSES];
    let bytes = u32::try_from(buffer.len() * size_of::<usize>()).map_err(io::Error::other)?;
    // SAFETY: the buffer is aligned for the list and has `bytes` writable bytes.
    if unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            buffer.as_mut_ptr().cast(),
            bytes,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call filled in the list header at the start of the buffer.
    let header = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
    let count = (header.NumberOfProcessIdsInList as usize).min(MAX_JOB_PROCESSES);
    let mut processes = Vec::with_capacity(count);
    for &id in &buffer[offset..offset + count] {
        let Ok(pid) = u32::try_from(id) else {
            continue;
        };
        let Some(process) = open(pid) else {
            continue;
        };
        let mut is_member = 0;
        // SAFETY: both handles are live and the result is writable.
        if unsafe { IsProcessInJob(process.as_raw_handle(), job, &mut is_member) } != 0
            && is_member != 0
        {
            processes.push(JobProcess { pid, process });
        }
    }
    Ok(processes)
}

/// Opens `pid` to measure and end it; only to measure it when ending is not allowed. `None` once
/// it is gone.
fn open(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: only query and terminate rights are requested; the handle is owned below.
    match owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            pid,
        )
    }) {
        Ok(process) => Some(process),
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            // SAFETY: query-only access does not change the target process.
            owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) }).ok()
        }
        Err(_) => None,
    }
}

impl JobProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    fn is_running(&self) -> io::Result<bool> {
        let mut code = 0;
        // SAFETY: the owned handle has query access and `code` is writable.
        if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(code == STILL_ACTIVE as u32)
    }

    /// The command line the process was started with, as it reports it.
    pub fn command_line(&self) -> io::Result<String> {
        let mut size = 4096u32;
        loop {
            let mut buffer = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
            let mut needed = 0u32;
            // SAFETY: the buffer is aligned for a UNICODE_STRING and has `size` writable bytes.
            let status = unsafe {
                NtQueryInformationProcess(
                    self.process.as_raw_handle(),
                    ProcessCommandLineInformation,
                    buffer.as_mut_ptr().cast(),
                    size,
                    &mut needed,
                )
            };
            if status == STATUS_INFO_LENGTH_MISMATCH && needed > size && needed <= MAX_COMMAND_LINE
            {
                size = needed;
                continue;
            }
            if status < 0 {
                return Err(io::Error::other(format!(
                    "could not read a process command line: {status:#x}"
                )));
            }
            // SAFETY: on success the buffer starts with the command line's UNICODE_STRING.
            let text = unsafe { &*buffer.as_ptr().cast::<UNICODE_STRING>() };
            let units = usize::from(text.Length) / 2;
            if units == 0 {
                return Ok(String::new());
            }
            let start = buffer.as_ptr() as usize;
            let end = start + buffer.len() * size_of::<usize>();
            let data = text.Buffer as usize;
            if data < start || data.saturating_add(units * 2) > end {
                return Err(io::Error::other(
                    "a process command line lies outside its buffer",
                ));
            }
            // SAFETY: the text was checked to lie inside the live buffer.
            let wide = unsafe { std::slice::from_raw_parts(text.Buffer, units) };
            return Ok(String::from_utf16_lossy(wide));
        }
    }

    /// Its private committed memory, what Task Manager shows as its commit size; `None` once it
    /// has exited.
    pub fn private_bytes(&self) -> io::Result<Option<u64>> {
        if !self.is_running()? {
            return Ok(None);
        }
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        // SAFETY: `counters` is writable and as large as its `cb` says.
        if unsafe {
            K32GetProcessMemoryInfo(
                self.process.as_raw_handle(),
                (&raw mut counters).cast(),
                counters.cb,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Some(counters.PrivateUsage as u64))
    }

    /// Ends the process; `false` when it had already exited.
    pub fn terminate(&self) -> io::Result<bool> {
        if !self.is_running()? {
            return Ok(false);
        }
        // SAFETY: the owned handle pins this exact process.
        if unsafe { TerminateProcess(self.process.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn reports_the_installed_memory() {
        assert!(physical_memory_bytes().unwrap() >= 1 << 30);
    }

    #[test]
    fn available_memory_is_part_of_the_installed() {
        let available = available_memory_bytes().unwrap();
        assert!(available > 0);
        assert!(available <= physical_memory_bytes().unwrap());
    }

    #[test]
    fn lists_measures_and_ends_the_processes_of_a_job() {
        let system = crate::command_prompt().unwrap();
        let mut command = Command::new(system.with_file_name("ping.exe"));
        command
            .args(["-n", "60", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = crate::spawn_std_child_with_handles(&mut command, &[]).unwrap();
        let processes = job_processes(child.id()).unwrap();
        let process = processes
            .iter()
            .find(|process| process.pid() == child.id())
            .unwrap();
        assert!(process.command_line().unwrap().contains("127.0.0.1"));
        assert!(process.private_bytes().unwrap().unwrap() > 0);
        assert!(process.terminate().unwrap());
        child.wait().unwrap();
        assert_eq!(process.private_bytes().unwrap(), None);
        assert!(!process.terminate().unwrap());
    }
}
