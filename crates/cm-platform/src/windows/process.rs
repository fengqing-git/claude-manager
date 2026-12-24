#![allow(unsafe_code)]

use crate::windows::{jobs, security::owned};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_time_us: u64,
    pub executable: PathBuf,
    pub process_group: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    AlreadyGone,
    NotOurs,
    Terminated,
    Killed,
}

impl ProcessIdentity {
    pub fn of(pid: u32) -> io::Result<Option<Self>> {
        // SAFETY: query-only access does not change the target process.
        let process = match owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
        {
            Ok(process) => process,
            Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        identity(process.as_raw_handle(), pid)
    }
    pub fn is_same_process(&self, other: &Self) -> bool {
        self.pid == other.pid
            && self.start_time_us == other.start_time_us
            && self.executable == other.executable
    }
}

pub(crate) fn identity(process: HANDLE, pid: u32) -> io::Result<Option<ProcessIdentity>> {
    let mut exit = 0;
    // SAFETY: process is a live query handle and exit is writable.
    if unsafe { GetExitCodeProcess(process, &mut exit) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if exit != 259 {
        return Ok(None);
    }
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: four initialized outputs are live for the query.
    if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    // SAFETY: path has len writable UTF-16 units and process is held throughout.
    if unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error());
    }
    path.truncate(len as usize);
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    Ok(Some(ProcessIdentity {
        pid,
        start_time_us: ticks.saturating_sub(116_444_736_000_000_000) / 10,
        executable: PathBuf::from(OsString::from_wide(&path)),
        process_group: pid,
    }))
}

pub fn terminate(recorded: &ProcessIdentity, grace: Duration) -> io::Result<Termination> {
    // SAFETY: ownership is checked against this same handle before termination.
    let process = match owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
            0,
            recorded.pid,
        )
    }) {
        Ok(process) => process,
        Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => {
            return Ok(Termination::AlreadyGone);
        }
        Err(error) => return Err(error),
    };
    let Some(current) = identity(process.as_raw_handle(), recorded.pid)? else {
        return Ok(Termination::AlreadyGone);
    };
    if !current.is_same_process(recorded) {
        return Ok(Termination::NotOurs);
    }
    // Windows has no SIGTERM equivalent; cooperative shutdown is done through the protocol.
    let timeout = u32::try_from(grace.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: the owned handle pins this process even if its numeric PID is reused later.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), timeout) } {
        WAIT_OBJECT_0 => return Ok(Termination::Terminated),
        WAIT_TIMEOUT => {}
        _ => return Err(io::Error::last_os_error()),
    }
    jobs::terminate(recorded.pid);
    // SAFETY: the identity was verified using this exact still-owned process handle.
    if unsafe { TerminateProcess(process.as_raw_handle(), 1) } == 0 {
        // A job termination may have completed first.
        // SAFETY: the process handle is still valid.
        if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != WAIT_OBJECT_0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(Termination::Killed)
}

/// The live children of `parent`. One that may not be looked at, as an elevated one, is left out.
pub fn child_processes(parent: u32) -> io::Result<Vec<ProcessIdentity>> {
    let Some(parent_identity) = ProcessIdentity::of(parent)? else {
        return Ok(Vec::new());
    };
    // SAFETY: snapshot creation reads the process table and returns an owned handle.
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })?;
    // SAFETY: the API requires dwSize; all remaining fields are initialized by Process32FirstW.
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: snapshot and fully sized output are valid.
    let mut found = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    let mut children = Vec::new();
    for _ in 0..65536 {
        if found == 0 {
            return Ok(children);
        }
        if entry.th32ParentProcessID == parent
            && let Ok(Some(child)) = ProcessIdentity::of(entry.th32ProcessID)
            && child.start_time_us >= parent_identity.start_time_us
        {
            children.push(child);
        }
        // SAFETY: both the snapshot and sized output remain live.
        found = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    Err(io::Error::other("process snapshot exceeded limit"))
}

pub(crate) fn executable_path_of(pid: u32) -> io::Result<Option<PathBuf>> {
    Ok(ProcessIdentity::of(pid)?.map(|process| process.executable))
}
