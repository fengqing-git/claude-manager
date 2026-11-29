//! A minimal FSEvents binding: one stream per watched folder, delivering file-level events to
//! a handler on its own serial dispatch queue.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::time::Duration;

use core_foundation_sys::array::{CFArrayCreate, CFArrayRef, kCFTypeArrayCallBacks};
use core_foundation_sys::base::{CFAllocatorRef, CFIndex, CFRelease, kCFAllocatorDefault};
use core_foundation_sys::string::{CFStringCreateWithBytes, kCFStringEncodingUTF8};

pub const MUST_SCAN_SUBDIRS: u32 = 0x0000_0001;
pub const USER_DROPPED: u32 = 0x0000_0002;
pub const KERNEL_DROPPED: u32 = 0x0000_0004;
pub const ROOT_CHANGED: u32 = 0x0000_0020;
pub const ITEM_RENAMED: u32 = 0x0000_0800;
pub const ITEM_IS_DIR: u32 = 0x0002_0000;
pub const ITEM_CLONED: u32 = 0x0040_0000;

const CREATE_FLAG_WATCH_ROOT: u32 = 0x0000_0004;
const CREATE_FLAG_FILE_EVENTS: u32 = 0x0000_0010;
const EVENT_ID_SINCE_NOW: u64 = u64::MAX;

type StreamRef = *mut c_void;
type QueueRef = *mut c_void;
type Callback =
    extern "C" fn(*const c_void, *mut c_void, usize, *mut c_void, *const u32, *const u64);

#[repr(C)]
struct StreamContext {
    version: CFIndex,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        allocator: CFAllocatorRef,
        callback: Callback,
        context: *const StreamContext,
        paths: CFArrayRef,
        since_when: u64,
        latency: f64,
        flags: u32,
    ) -> StreamRef;
    fn FSEventStreamSetDispatchQueue(stream: StreamRef, queue: QueueRef);
    fn FSEventStreamStart(stream: StreamRef) -> u8;
    fn FSEventStreamFlushSync(stream: StreamRef);
    fn FSEventStreamStop(stream: StreamRef);
    fn FSEventStreamInvalidate(stream: StreamRef);
    fn FSEventStreamRelease(stream: StreamRef);
}

// libdispatch is part of libSystem.
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> QueueRef;
    fn dispatch_sync_f(queue: QueueRef, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(object: *mut c_void);
}

/// One event: an absolute path and its `kFSEventStreamEventFlag*` bits.
pub struct RawEvent<'a> {
    pub path: &'a [u8],
    pub flags: u32,
}

pub type Handler = Box<dyn Fn(&[RawEvent<'_>]) + Send + Sync>;

/// A running stream. Dropping it stops the stream and waits for a delivery in progress.
pub struct Stream {
    raw: StreamRef,
    queue: QueueRef,
    handler: *mut Handler,
}

// SAFETY: FSEvents streams and dispatch queues may be stopped and released from any thread,
// and the handler they call is `Send + Sync`.
unsafe impl Send for Stream {}

impl Stream {
    pub fn start(path: &Path, latency: Duration, handler: Handler) -> io::Result<Self> {
        let handler = Box::into_raw(Box::new(handler));
        let context = StreamContext {
            version: 0,
            info: handler.cast(),
            retain: ptr::null(),
            release: ptr::null(),
            copy_description: ptr::null(),
        };
        let bytes = path.as_os_str().as_bytes();
        let length = CFIndex::try_from(bytes.len()).map_err(io::Error::other)?;
        // SAFETY: `bytes` is valid for `length` bytes; the string and array are released
        // below once the stream holds its own references.
        let raw = unsafe {
            let string = CFStringCreateWithBytes(
                kCFAllocatorDefault,
                bytes.as_ptr(),
                length,
                kCFStringEncodingUTF8,
                0,
            );
            if string.is_null() {
                drop(Box::from_raw(handler));
                return Err(io::Error::other("the folder path is not valid UTF-8"));
            }
            let values = [string.cast::<c_void>()];
            let paths = CFArrayCreate(
                kCFAllocatorDefault,
                values.as_ptr(),
                1,
                &kCFTypeArrayCallBacks,
            );
            let raw = FSEventStreamCreate(
                kCFAllocatorDefault,
                deliver,
                &context,
                paths,
                EVENT_ID_SINCE_NOW,
                latency.as_secs_f64(),
                CREATE_FLAG_FILE_EVENTS | CREATE_FLAG_WATCH_ROOT,
            );
            CFRelease(paths.cast());
            CFRelease(string.cast());
            raw
        };
        if raw.is_null() {
            // SAFETY: the stream was not created, so nothing else refers to the handler.
            drop(unsafe { Box::from_raw(handler) });
            return Err(io::Error::other("FSEvents refused to watch the folder"));
        }
        // SAFETY: the label is a NUL-terminated string; a null attribute makes a serial queue.
        let queue = unsafe {
            dispatch_queue_create(
                c"dev.zoe.claude-manager.folder-events".as_ptr(),
                ptr::null(),
            )
        };
        let stream = Self {
            raw,
            queue,
            handler,
        };
        // SAFETY: `raw` and `queue` are live; once dropped, `stream` tears both down.
        let started = unsafe {
            FSEventStreamSetDispatchQueue(raw, queue);
            FSEventStreamStart(raw)
        };
        if started == 0 {
            return Err(io::Error::other(
                "FSEvents could not start watching the folder",
            ));
        }
        Ok(stream)
    }

    /// Delivers events that are still waiting out the latency, and returns once delivered.
    pub fn flush(&self) {
        // SAFETY: the stream is live and started.
        unsafe { FSEventStreamFlushSync(self.raw) };
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: `raw` and `queue` are live. Invalidating stops further deliveries; the empty
        // synchronous block waits out a delivery already running on the serial queue, after
        // which nothing refers to the handler any more.
        unsafe {
            FSEventStreamStop(self.raw);
            FSEventStreamInvalidate(self.raw);
            dispatch_sync_f(self.queue, ptr::null_mut(), nothing);
            FSEventStreamRelease(self.raw);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.handler));
        }
    }
}

extern "C" fn nothing(_: *mut c_void) {}

extern "C" fn deliver(
    _stream: *const c_void,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    _ids: *const u64,
) {
    if info.is_null() || paths.is_null() || flags.is_null() {
        return;
    }
    // SAFETY: FSEvents passes `count` C strings and `count` flags (no CF types were asked
    // for), valid for this call; `info` is the handler, alive until the stream is dropped.
    let (handler, paths, flags) = unsafe {
        (
            &*info.cast::<Handler>(),
            std::slice::from_raw_parts(paths.cast::<*const c_char>(), count),
            std::slice::from_raw_parts(flags, count),
        )
    };
    let events: Vec<RawEvent<'_>> = paths
        .iter()
        .zip(flags)
        .filter(|(path, _)| !path.is_null())
        .map(|(path, flags)| RawEvent {
            // SAFETY: each non-null path is a NUL-terminated string valid for this call.
            path: unsafe { CStr::from_ptr(*path) }.to_bytes(),
            flags: *flags,
        })
        .collect();
    handler(&events);
}
