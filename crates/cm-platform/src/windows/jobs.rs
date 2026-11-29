#![allow(unsafe_code)]

use super::security::owned;
use crate::windows_child_thread_policy::{self as thread_policy, Identity, Thread};
use std::collections::HashMap;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock, PoisonError};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, FILETIME, HANDLE};
use windows_sys::Win32::System::Diagnostics::ProcessSnapshotting::{
    HPSS, HPSSWALK, PSS_CAPTURE_THREADS, PSS_THREAD_ENTRY, PSS_WALK_THREADS, PssCaptureSnapshot,
    PssFreeSnapshot, PssWalkMarkerCreate, PssWalkMarkerFree, PssWalkSnapshot,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIdOfThread, GetThreadTimes, INFINITE, OpenProcess, OpenThread,
    PROCESS_SYNCHRONIZE, ResumeThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
    WaitForSingleObject,
};

fn jobs() -> &'static Mutex<HashMap<u32, OwnedHandle>> {
    static JOBS: OnceLock<Mutex<HashMap<u32, OwnedHandle>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn attach(process: HANDLE, pid: u32) -> io::Result<()> {
    attach_with(process, pid, false)
}

/// [`attach`], letting the child start processes outside the job with
/// `CREATE_BREAKAWAY_FROM_JOB` when `allow_breakaway`.
pub(crate) fn attach_with(process: HANDLE, pid: u32, allow_breakaway: bool) -> io::Result<()> {
    let extra = if allow_breakaway {
        JOB_OBJECT_LIMIT_BREAKAWAY_OK
    } else {
        0
    };
    attach_limited(process, pid, extra)
}

/// [`attach`], for a program whose crashes must end silently: Windows Error Reporting would hand
/// its memory to a system service that uses the computer's own network.
pub(crate) fn attach_silent_crashes(process: HANDLE, pid: u32) -> io::Result<()> {
    attach_limited(process, pid, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION)
}

fn attach_limited(process: HANDLE, pid: u32, extra: u32) -> io::Result<()> {
    // SAFETY: unnamed jobs require no attributes; the returned handle is owned below.
    let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
    // SAFETY: zero initializes the optional limits; only the flags field is required.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | extra;
    // SAFETY: both handles are live and limits points to the complete typed structure.
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the child is still suspended, so it cannot create an escaping descendant.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: only synchronization access is requested for the new child.
    let wait = owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) })?;
    jobs()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(pid, job);
    let monitor = std::thread::Builder::new()
        .name("cm-job-reaper".into())
        .spawn(move || {
            // SAFETY: the owned process handle remains live until the wait finishes.
            unsafe { WaitForSingleObject(wait.as_raw_handle(), INFINITE) };
            jobs()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&pid);
        });
    if let Err(error) = monitor {
        jobs()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&pid);
        return Err(error);
    }
    resume(process, pid)
}

struct Snapshot(HPSS);
impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: PssCaptureSnapshot placed this owned snapshot in the caller process.
        unsafe { PssFreeSnapshot(GetCurrentProcess(), self.0) };
    }
}

struct Marker(HPSSWALK);
impl Drop for Marker {
    fn drop(&mut self) {
        // SAFETY: this owned marker is released exactly once, before its snapshot.
        unsafe { PssWalkMarkerFree(self.0) };
    }
}

fn suspended_thread(process: HANDLE, pid: u32) -> io::Result<Identity> {
    let mut snapshot = null_mut();
    // SAFETY: process is the new suspended child's original handle; output is writable.
    let status = unsafe { PssCaptureSnapshot(process, PSS_CAPTURE_THREADS, 0, &mut snapshot) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let snapshot = Snapshot(snapshot);
    let mut marker = null_mut();
    // SAFETY: the default allocator is selected and marker is writable.
    let status = unsafe { PssWalkMarkerCreate(null(), &mut marker) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let marker = Marker(marker);
    let mut complete = false;
    let threads = std::iter::from_fn(|| {
        if complete {
            return None;
        }
        let mut entry = PSS_THREAD_ENTRY::default();
        // SAFETY: the owned snapshot and marker are live; entry has the supplied size.
        let status = unsafe {
            PssWalkSnapshot(
                snapshot.0,
                PSS_WALK_THREADS,
                marker.0,
                (&mut entry as *mut PSS_THREAD_ENTRY).cast(),
                size_of::<PSS_THREAD_ENTRY>() as u32,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            complete = true;
            return None;
        }
        if status != 0 {
            complete = true;
            return Some(Err(io::Error::from_raw_os_error(status as i32)));
        }
        Some(Ok(Thread {
            identity: Identity {
                process_id: entry.ProcessId,
                thread_id: entry.ThreadId,
                creation_time: thread_policy::file_time(
                    entry.CreateTime.dwLowDateTime,
                    entry.CreateTime.dwHighDateTime,
                ),
            },
            exit_status: entry.ExitStatus,
            flags: entry.Flags as u32,
            suspend_count: entry.SuspendCount,
        }))
    });
    thread_policy::select(pid, threads)
}

fn resume(process: HANDLE, pid: u32) -> io::Result<()> {
    let identity = suspended_thread(process, pid)?;
    // SAFETY: only resume and limited identity-query rights are requested for the selected TID.
    let thread = owned(unsafe {
        OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            identity.thread_id,
        )
    })?;
    // SAFETY: the owned thread handle is live and has limited query access.
    let owner = unsafe { GetProcessIdOfThread(thread.as_raw_handle()) };
    if owner == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all four FILETIME outputs are writable and the owned handle has query access.
    if unsafe {
        GetThreadTimes(
            thread.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    identity.verify(
        owner,
        thread_policy::file_time(created.dwLowDateTime, created.dwHighDateTime),
    )?;
    // SAFETY: owner and creation time match the unique suspended child thread; resume once.
    let previous = unsafe { ResumeThread(thread.as_raw_handle()) };
    if previous == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    thread_policy::resumed(previous)
}

/// Runs `inspect` with the job of the process started as `pid`, while that job is recorded.
pub(crate) fn with_job<T>(pid: u32, inspect: impl FnOnce(HANDLE) -> T) -> Option<T> {
    let jobs = jobs().lock().unwrap_or_else(PoisonError::into_inner);
    // The handle stays owned by the map, which the lock keeps from changing during `inspect`.
    jobs.get(&pid).map(|job| inspect(job.as_raw_handle()))
}

pub(crate) fn terminate(pid: u32) {
    let jobs = jobs().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(job) = jobs.get(&pid) {
        // SAFETY: the stored job handle is owned and cannot disappear while the lock is held.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
    }
}
