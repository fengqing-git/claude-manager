//! Windows power requests, and suspend and resume callbacks that need no window.
#![allow(unsafe_code)]

use std::ffi::{OsStr, c_void};
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerClearRequest, PowerCreateRequest,
    PowerRegisterSuspendResumeNotification, PowerRequestSystemRequired, PowerSetRequest,
    PowerUnregisterSuspendResumeNotification,
};
use windows_sys::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
};

use super::PowerError;
use super::awake::{Assertion, Backend};
use super::events::Dispatcher;
use crate::windows::security::wide;

/// `POWER_REQUEST_CONTEXT_VERSION`
const CONTEXT_VERSION: u32 = 0;

pub(super) struct Requests;

/// A power request object with `PowerRequestSystemRequired` set.
struct Request(HANDLE);

// SAFETY: a power request handle may be cleared and closed from any thread.
unsafe impl Send for Request {}

impl Backend for Requests {
    fn acquire(&self, reason: &str) -> Result<Assertion, PowerError> {
        let mut reason = wide(OsStr::new(reason)).map_err(PowerError::StayAwake)?;
        let context = REASON_CONTEXT {
            Version: CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
        };
        // SAFETY: the context and its NUL-terminated string are live for this synchronous
        // call, which copies them into the request.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(PowerError::StayAwake(io::Error::last_os_error()));
        }
        // SAFETY: `handle` is the power request just created.
        if unsafe { PowerSetRequest(handle, PowerRequestSystemRequired) } == 0 {
            let error = io::Error::last_os_error();
            // SAFETY: the request was never set, so closing it is all that is left.
            unsafe { CloseHandle(handle) };
            return Err(PowerError::StayAwake(error));
        }
        Ok(Box::new(Request(handle)))
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: the request was set once in `acquire` and is cleared and closed only here.
        unsafe {
            if PowerClearRequest(self.0, PowerRequestSystemRequired) == 0 {
                tracing::warn!(
                    error = %io::Error::last_os_error(),
                    "could not clear the power request"
                );
            }
            CloseHandle(self.0);
        }
    }
}

/// Callbacks find their dispatcher by id, so one that arrives after its watch ended
/// finds nothing instead of freed memory.
static WATCHES: Mutex<Vec<(usize, Arc<Dispatcher>)>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

/// The list stays consistent even if a holder panicked; there is nothing to repair.
fn watches() -> MutexGuard<'static, Vec<(usize, Arc<Dispatcher>)>> {
    WATCHES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forget(id: usize) {
    watches().retain(|(watch, _)| *watch != id);
}

pub(crate) struct Watch {
    id: usize,
    handle: isize,
    _parameters: Box<Parameters>,
}

/// Kept for the registration's lifetime in case the system refers back to it.
struct Parameters(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS);

// SAFETY: the context is an integer id, not a pointer, and the system only reads it.
unsafe impl Send for Parameters {}

impl Watch {
    pub(crate) fn start(dispatcher: Arc<Dispatcher>) -> Result<Self, PowerError> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        watches().push((id, dispatcher));
        let mut parameters = Box::new(Parameters(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(deliver),
            Context: ptr::without_provenance_mut(id),
        }));
        let mut handle = ptr::null_mut();
        // SAFETY: with DEVICE_NOTIFY_CALLBACK the recipient is the subscribe parameters,
        // which outlive the registration; the out-pointer is valid.
        let status = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&mut parameters.0 as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut handle,
            )
        };
        if status != ERROR_SUCCESS {
            forget(id);
            return Err(PowerError::Watch(io::Error::from_raw_os_error(
                status as i32,
            )));
        }
        Ok(Self {
            id,
            handle: handle as isize,
            _parameters: parameters,
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful registration and is unregistered once.
        let status = unsafe { PowerUnregisterSuspendResumeNotification(self.handle) };
        if status != ERROR_SUCCESS {
            tracing::warn!(
                error = %io::Error::from_raw_os_error(status as i32),
                "could not stop the suspend notifications"
            );
        }
        forget(self.id);
    }
}

/// Runs on a thread of the system's. Windows allows about two seconds for the suspend
/// notification, shared by every process.
unsafe extern "system" fn deliver(
    context: *const c_void,
    kind: u32,
    _setting: *const c_void,
) -> u32 {
    let id = context.addr();
    let dispatcher = watches()
        .iter()
        .find(|(watch, _)| *watch == id)
        .map(|(_, dispatcher)| Arc::clone(dispatcher));
    if let Some(dispatcher) = dispatcher {
        match kind {
            PBT_APMSUSPEND => dispatcher.will_sleep(),
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => dispatcher.woke(),
            _ => {}
        }
    }
    ERROR_SUCCESS
}
