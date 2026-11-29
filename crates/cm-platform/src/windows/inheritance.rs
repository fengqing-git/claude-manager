#![allow(unsafe_code)]

use std::io;
use std::mem::{align_of, size_of};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessHandleInformation};
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_HANDLE, GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, NTSTATUS,
    RtlNtStatusToDosError, SetHandleInformation,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Serializes every platform spawn while clearing undeclared inherited handles. Win32 FFI
/// resources are always created non-inheritable; Rust creates only this child's stdio later.
pub(crate) fn guard() -> io::Result<MutexGuard<'static, ()>> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    seal()?;
    Ok(guard)
}

const MAX_HANDLES: usize = 65536;
const STATUS_INFO_LENGTH_MISMATCH: NTSTATUS = 0xC000_0004_u32 as NTSTATUS;

/// `PROCESS_HANDLE_TABLE_ENTRY_INFO`: one handle in a `ProcessHandleInformation` answer.
#[repr(C)]
#[derive(Clone, Copy)]
struct HandleEntry {
    handle: HANDLE,
    _handle_count: usize,
    _pointer_count: usize,
    _granted_access: u32,
    _object_type_index: u32,
    _attributes: u32,
    _reserved: u32,
}

/// `PROCESS_HANDLE_SNAPSHOT_INFORMATION` up to its entries.
#[repr(C)]
struct SnapshotHeader {
    count: usize,
    _reserved: usize,
}

fn seal() -> io::Result<()> {
    for handle in handles()? {
        let mut flags = 0;
        // SAFETY: this numeric handle came from our own handle table, never another process's;
        // one closed since is reported as invalid.
        if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_INVALID_HANDLE as i32) {
                continue;
            }
            return Err(error);
        }
        if flags & HANDLE_FLAG_INHERIT != 0 {
            // SAFETY: clearing inheritance does not close the handle or alter its access rights.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_INVALID_HANDLE as i32) {
                    return Err(error);
                }
            }
        }
    }
    Ok(())
}

/// This process's open handles. The Process Snapshotting API (`PssCaptureSnapshot` with
/// `PSS_CAPTURE_HANDLES`) faults inside ntdll on Windows 10 22H2, so the handle table is read
/// directly.
fn handles() -> io::Result<Vec<HANDLE>> {
    let mut length = 64 * 1024;
    for _ in 0..8 {
        let mut buffer = vec![0_usize; length / size_of::<usize>()];
        let mut needed = 0_u32;
        // SAFETY: the pointer-aligned buffer is writable for `length` bytes.
        let status = unsafe {
            NtQueryInformationProcess(
                GetCurrentProcess(),
                ProcessHandleInformation,
                buffer.as_mut_ptr().cast(),
                u32::try_from(length).map_err(io::Error::other)?,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Other threads may open handles before the next attempt.
            length = (needed as usize).max(length) + 16 * 1024;
            length = length.next_multiple_of(size_of::<usize>());
            continue;
        }
        if status < 0 {
            // SAFETY: RtlNtStatusToDosError accepts any NTSTATUS value.
            let code = unsafe { RtlNtStatusToDosError(status) };
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        return entries(&buffer);
    }
    Err(io::Error::other("the handle table kept growing"))
}

fn entries(buffer: &[usize]) -> io::Result<Vec<HANDLE>> {
    const { assert!(align_of::<HandleEntry>() <= align_of::<usize>()) };
    const { assert!(size_of::<SnapshotHeader>().is_multiple_of(align_of::<HandleEntry>())) };
    let bytes = size_of_val(buffer);
    // SAFETY: the buffer holds at least a header, which is plain integers.
    let count = unsafe { buffer.as_ptr().cast::<SnapshotHeader>().read() }.count;
    if count > MAX_HANDLES {
        return Err(io::Error::other(
            "handle snapshot exceeded the spawn safety limit",
        ));
    }
    let available = (bytes - size_of::<SnapshotHeader>()) / size_of::<HandleEntry>();
    if count > available {
        return Err(io::Error::other("the handle snapshot is truncated"));
    }
    // SAFETY: the entries start right after the header and `count` of them fit in the buffer.
    let first = unsafe {
        buffer
            .as_ptr()
            .cast::<u8>()
            .add(size_of::<SnapshotHeader>())
            .cast::<HandleEntry>()
    };
    // SAFETY: each index is below `count`, checked against the buffer above.
    Ok((0..count)
        .map(|index| unsafe { first.add(index).read() }.handle)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Threading::CreateEventW;
    #[test]
    fn clears_an_undeclared_inheritable_handle() {
        let mut attributes = crate::windows::security::PrivateSecurity::new()
            .unwrap()
            .attributes();
        attributes.lpSecurityDescriptor = null_mut();
        attributes.bInheritHandle = 1;
        // SAFETY: the event is unnamed and receives its own owned handle.
        let event = crate::windows::security::owned(unsafe {
            CreateEventW(&attributes, 0, 0, std::ptr::null())
        })
        .unwrap();
        let guard = guard().unwrap();
        let mut flags = 0;
        // SAFETY: the owned event remains live during the query.
        assert_ne!(
            unsafe { GetHandleInformation(event.as_raw_handle(), &mut flags) },
            0
        );
        assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
        drop(guard);
    }

    #[test]
    fn lists_this_process_handles() {
        // SAFETY: the event is unnamed and receives its own owned handle.
        let event = crate::windows::security::owned(unsafe {
            CreateEventW(std::ptr::null(), 0, 0, std::ptr::null())
        })
        .unwrap();
        let listed = handles().unwrap();
        assert!(listed.contains(&event.as_raw_handle()));
        assert!(listed.len() > 1);
    }

    #[test]
    fn refuses_a_truncated_or_oversized_snapshot() {
        let mut buffer = vec![0_usize; 2 + 5];
        buffer[0] = 1;
        assert_eq!(entries(&buffer).unwrap().len(), 1);
        buffer[0] = 2;
        assert!(entries(&buffer).is_err());
        buffer[0] = MAX_HANDLES + 1;
        assert!(entries(&buffer).is_err());
    }
}
