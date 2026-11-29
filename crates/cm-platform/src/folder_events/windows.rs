//! A cancellable recursive ReadDirectoryChangesW stream. Lost events trigger rescans.
#![allow(unsafe_code)]
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::*;
use windows_sys::Win32::System::Threading::*;

pub const MUST_SCAN_SUBDIRS: u32 = 1;
pub const USER_DROPPED: u32 = 2;
pub const KERNEL_DROPPED: u32 = 4;
pub const ROOT_CHANGED: u32 = 0x20;
pub const ITEM_RENAMED: u32 = 0x800;
pub const ITEM_IS_DIR: u32 = 0x20000;
pub const ITEM_CLONED: u32 = 0x400000;
pub struct RawEvent<'a> {
    pub path: &'a [u8],
    pub flags: u32,
}
pub type Handler = Box<dyn Fn(&[RawEvent<'_>]) + Send + Sync>;

struct Signals {
    stop: OwnedHandle,
    flush: OwnedHandle,
    generation: Mutex<(u64, u64)>,
    changed: Condvar,
}
pub struct Stream {
    signals: Arc<Signals>,
    thread: Option<JoinHandle<()>>,
}

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: No name or inherited security attributes; the returned handle is uniquely owned.
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The successful CreateEventW result transfers its ownership here.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}
fn signal(handle: &OwnedHandle) {
    // SAFETY: The event is live for the duration of the call.
    unsafe {
        SetEvent(handle.as_raw_handle());
    }
}
fn reset(handle: &OwnedHandle) {
    // SAFETY: The event is live for the duration of the call.
    unsafe {
        ResetEvent(handle.as_raw_handle());
    }
}
fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OVERLAPPED,
        )
        .open(path)?;
    use std::os::windows::fs::MetadataExt;
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "watch root is not a plain directory",
        ));
    }
    Ok(file)
}
impl Stream {
    pub fn start(path: &Path, _latency: Duration, handler: Handler) -> io::Result<Self> {
        if path.to_str().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "watch root is not Unicode",
            ));
        }
        let file = open(path)?;
        let completion = event()?;
        let signals = Arc::new(Signals {
            stop: event()?,
            flush: event()?,
            generation: Mutex::new((0, 0)),
            changed: Condvar::new(),
        });
        let worker_signals = Arc::clone(&signals);
        let path = path.to_owned();
        let thread = std::thread::Builder::new()
            .name("cm-folder-events".into())
            .spawn(move || run(path, file, completion, &worker_signals, &handler))?;
        Ok(Self {
            signals,
            thread: Some(thread),
        })
    }
    pub fn flush(&self) {
        let mut generation = self
            .signals
            .generation
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        generation.0 = generation.0.wrapping_add(1);
        let wanted = generation.0;
        signal(&self.signals.flush);
        let _ = self.signals.changed.wait_timeout_while(
            generation,
            Duration::from_secs(2),
            |generation| generation.1 != wanted,
        );
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        signal(&self.signals.stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn rescan(handler: &Handler, flag: u32) {
    handler(&[RawEvent {
        path: &[],
        flags: flag,
    }]);
}
fn acknowledge(signals: &Signals) {
    let mut generation = signals
        .generation
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    generation.1 = generation.0;
    signals.changed.notify_all();
}
fn stopped(signals: &Signals) -> bool {
    // SAFETY: The event handle is live; zero timeout does not block.
    unsafe { WaitForSingleObject(signals.stop.as_raw_handle(), 0) == WAIT_OBJECT_0 }
}

fn run(
    path: PathBuf,
    mut file: File,
    completion: OwnedHandle,
    signals: &Signals,
    handler: &Handler,
) {
    loop {
        if stopped(signals) {
            break;
        }
        if let Err(error) = watch(&path, &file, &completion, signals, handler) {
            tracing::warn!(%error, "directory notifications interrupted; rescanning until watch resumes");
            rescan(handler, USER_DROPPED);
        } else {
            break;
        }
        // Do not silently leave a folder unguarded after an invalidated handle or overflow.
        loop {
            if stopped(signals) {
                acknowledge(signals);
                return;
            }
            // SAFETY: The stop event stays valid; this bounds retries without blocking shutdown.
            unsafe {
                WaitForSingleObject(signals.stop.as_raw_handle(), 1000);
            }
            acknowledge(signals);
            rescan(handler, ROOT_CHANGED);
            if let Ok(reopened) = open(&path) {
                file = reopened;
                break;
            }
        }
    }
    acknowledge(signals);
}

fn watch(
    path: &Path,
    file: &File,
    completion: &OwnedHandle,
    signals: &Signals,
    handler: &Handler,
) -> io::Result<()> {
    let identity = crate::file_identity(file)?;
    let mut buffer = vec![0u32; 16 * 1024];
    let mut overlapped = Box::<OVERLAPPED>::default();
    overlapped.hEvent = completion.as_raw_handle();
    let handles = [
        signals.stop.as_raw_handle(),
        completion.as_raw_handle(),
        signals.flush.as_raw_handle(),
    ];
    loop {
        reset(completion);
        // SAFETY: The DWORD-aligned buffer and pinned OVERLAPPED live until completion/cancellation is drained.
        if unsafe {
            ReadDirectoryChangesW(
                file.as_raw_handle(),
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 4) as u32,
                1,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_CREATION
                    | FILE_NOTIFY_CHANGE_SECURITY,
                std::ptr::null_mut(),
                &raw mut *overlapped,
                None,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let result = wait_pending(path, file, identity, &handles, signals, handler);
        if !matches!(result, Ok(true)) {
            // SAFETY: Cancellation targets this live operation; completion is drained before freeing buffers.
            unsafe {
                CancelIoEx(file.as_raw_handle(), &raw const *overlapped);
            }
            let mut ignored = 0;
            // SAFETY: The pending buffer and OVERLAPPED still belong to this frame.
            unsafe {
                GetOverlappedResult(
                    file.as_raw_handle(),
                    &raw const *overlapped,
                    &raw mut ignored,
                    1,
                );
            }
            return result.map(|_| ());
        }
        let mut length = 0;
        // SAFETY: The completion event signalled; this reads the result of the current operation.
        if unsafe {
            GetOverlappedResult(
                file.as_raw_handle(),
                &raw const *overlapped,
                &raw mut length,
                0,
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NOTIFY_ENUM_DIR as i32) {
                rescan(handler, KERNEL_DROPPED);
            } else {
                return Err(error);
            }
        } else if length == 0 {
            rescan(handler, KERNEL_DROPPED);
        } else {
            // SAFETY: Windows returned an initialized byte count within the live DWORD allocation.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    buffer.as_ptr().cast::<u8>(),
                    (length as usize).min(buffer.len() * 4),
                )
            };
            deliver(path, bytes, handler);
        }
        acknowledge(signals);
    }
}
fn wait_pending(
    path: &Path,
    file: &File,
    identity: (u64, u64),
    handles: &[HANDLE; 3],
    signals: &Signals,
    handler: &Handler,
) -> io::Result<bool> {
    loop {
        // SAFETY: All three event handles remain live for the worker's lifetime.
        let ready = unsafe { WaitForMultipleObjects(3, handles.as_ptr(), 0, 1000) };
        match ready {
            WAIT_OBJECT_0 => return Ok(false),
            value if value == WAIT_OBJECT_0 + 1 => return Ok(true),
            value if value == WAIT_OBJECT_0 + 2 => {
                reset(&signals.flush);
                // If notifications arrived alongside flush, process them before acknowledging the barrier.
                // SAFETY: The completion event is owned by this worker.
                if unsafe { WaitForSingleObject(handles[1], 0) } == WAIT_OBJECT_0 {
                    return Ok(true);
                }
                if !root_matches(path, identity) {
                    rescan(handler, ROOT_CHANGED);
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "watch root changed",
                    ));
                }
                acknowledge(signals);
            }
            WAIT_TIMEOUT => {
                let same = root_matches(path, identity);
                if !same {
                    rescan(handler, ROOT_CHANGED);
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "watch root changed",
                    ));
                }
                let _ = file;
            }
            _ => return Err(io::Error::last_os_error()),
        }
    }
}
fn root_matches(path: &Path, identity: (u64, u64)) -> bool {
    open(path)
        .and_then(|file| crate::file_identity(&file))
        .is_ok_and(|current| current == identity)
}

fn deliver(root: &Path, bytes: &[u8], handler: &Handler) {
    match super::notifications::decode(bytes) {
        Ok(events) => {
            let paths: Vec<_> = events
                .iter()
                .map(|(name, _)| root.join(name).to_string_lossy().into_owned())
                .collect();
            let events: Vec<_> = events
                .iter()
                .zip(&paths)
                .map(|((_, action), path)| RawEvent {
                    path: path.as_bytes(),
                    flags: if matches!(action, 1 | 4 | 5) {
                        ITEM_RENAMED | ITEM_IS_DIR
                    } else {
                        0
                    },
                })
                .collect();
            handler(&events);
        }
        Err(_) => rescan(handler, KERNEL_DROPPED),
    }
}
