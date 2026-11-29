//! IOKit power management: an idle-sleep assertion, and the root power domain's sleep and
//! wake messages on a serial dispatch queue of their own.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_void};
use std::fmt;
use std::io;
use std::ptr;
use std::sync::Arc;

use core_foundation_sys::base::{CFIndex, CFRelease, kCFAllocatorDefault};
use core_foundation_sys::string::{CFStringCreateWithBytes, CFStringRef, kCFStringEncodingUTF8};

use super::PowerError;
use super::awake::{Assertion, Backend};
use super::events::Dispatcher;

type IoReturn = i32;
type MachPort = u32;
type NotificationPortRef = *mut c_void;
type QueueRef = *mut c_void;
type InterestCallback = extern "C" fn(*mut c_void, MachPort, u32, *mut c_void);

const SUCCESS: IoReturn = 0;
/// `kIOPMAssertionLevelOn`
const LEVEL_ON: u32 = 255;
/// `kIOPMAssertPreventUserIdleSystemSleep`: idle sleep only; the display may still sleep.
const PREVENT_IDLE_SLEEP: &str = "PreventUserIdleSystemSleep";
/// `kIOMessageCanSystemSleep`, `kIOMessageSystemWillSleep`, `kIOMessageSystemHasPoweredOn`
const CAN_SYSTEM_SLEEP: u32 = 0xe000_0270;
const SYSTEM_WILL_SLEEP: u32 = 0xe000_0280;
const SYSTEM_HAS_POWERED_ON: u32 = 0xe000_0300;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut u32,
    ) -> IoReturn;
    fn IOPMAssertionRelease(id: u32) -> IoReturn;
    fn IORegisterForSystemPower(
        refcon: *mut c_void,
        port: *mut NotificationPortRef,
        callback: InterestCallback,
        notifier: *mut MachPort,
    ) -> MachPort;
    fn IODeregisterForSystemPower(notifier: *mut MachPort) -> IoReturn;
    fn IOAllowPowerChange(root: MachPort, notification: isize) -> IoReturn;
    fn IONotificationPortSetDispatchQueue(port: NotificationPortRef, queue: QueueRef);
    fn IONotificationPortDestroy(port: NotificationPortRef);
    fn IOServiceClose(connect: MachPort) -> IoReturn;
}

// libdispatch is part of libSystem.
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> QueueRef;
    fn dispatch_sync_f(queue: QueueRef, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(object: *mut c_void);
}

/// An `IOReturn` that was not `kIOReturnSuccess`.
#[derive(Debug)]
struct IoKitError(IoReturn);

impl fmt::Display for IoKitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "IOKit returned {:#010x}", self.0)
    }
}

impl std::error::Error for IoKitError {}

fn iokit_error(code: IoReturn) -> io::Error {
    io::Error::other(IoKitError(code))
}

struct CfString(CFStringRef);

impl CfString {
    fn new(text: &str) -> io::Result<Self> {
        let length = CFIndex::try_from(text.len()).map_err(io::Error::other)?;
        // SAFETY: `text` is valid UTF-8 for `length` bytes; the string is copied.
        let string = unsafe {
            CFStringCreateWithBytes(
                kCFAllocatorDefault,
                text.as_ptr(),
                length,
                kCFStringEncodingUTF8,
                0,
            )
        };
        if string.is_null() {
            return Err(io::Error::other("CoreFoundation could not make a string"));
        }
        Ok(Self(string))
    }
}

impl Drop for CfString {
    fn drop(&mut self) {
        // SAFETY: this owns the one reference CFStringCreateWithBytes returned.
        unsafe { CFRelease(self.0.cast()) };
    }
}

pub(super) struct Assertions;

struct Held(u32);

impl Backend for Assertions {
    fn acquire(&self, reason: &str) -> Result<Assertion, PowerError> {
        let kind = CfString::new(PREVENT_IDLE_SLEEP).map_err(PowerError::StayAwake)?;
        let name = CfString::new(reason).map_err(PowerError::StayAwake)?;
        let mut id = 0;
        // SAFETY: both strings are live for this synchronous call, which copies them.
        let code = unsafe { IOPMAssertionCreateWithName(kind.0, LEVEL_ON, name.0, &mut id) };
        if code != SUCCESS {
            return Err(PowerError::StayAwake(iokit_error(code)));
        }
        Ok(Box::new(Held(id)))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: the id came from a successful IOPMAssertionCreateWithName and is released
        // only here, once.
        let code = unsafe { IOPMAssertionRelease(self.0) };
        if code != SUCCESS {
            tracing::warn!(error = %IoKitError(code), "could not release the idle sleep assertion");
        }
    }
}

/// Everything the callback needs. Written before the port is attached to the queue and
/// only read afterwards, until the teardown on that same queue.
struct Registration {
    dispatcher: Arc<Dispatcher>,
    root: MachPort,
    port: NotificationPortRef,
    notifier: MachPort,
}

pub(crate) struct Watch {
    registration: *mut Registration,
    queue: QueueRef,
}

// SAFETY: after `start`, the registration is touched only on its serial queue, and dropping
// the watch from any thread runs the teardown there synchronously.
unsafe impl Send for Watch {}

impl Watch {
    pub(crate) fn start(dispatcher: Arc<Dispatcher>) -> Result<Self, PowerError> {
        let registration = Box::into_raw(Box::new(Registration {
            dispatcher,
            root: 0,
            port: ptr::null_mut(),
            notifier: 0,
        }));
        let mut port = ptr::null_mut();
        let mut notifier = 0;
        // SAFETY: the out-pointers are valid; `registration` stays allocated until the
        // teardown, after which no callback can run.
        let root = unsafe {
            IORegisterForSystemPower(registration.cast(), &mut port, deliver, &mut notifier)
        };
        if root == 0 || port.is_null() {
            // SAFETY: registration failed, so nothing else refers to `registration`.
            drop(unsafe { Box::from_raw(registration) });
            return Err(PowerError::Watch(io::Error::other(
                "IOKit refused to report system sleep",
            )));
        }
        // SAFETY: no callback runs before the port has a queue, so this is the only access.
        unsafe {
            (*registration).root = root;
            (*registration).port = port;
            (*registration).notifier = notifier;
        }
        // SAFETY: the label is NUL terminated; a null attribute makes a serial queue.
        let queue = unsafe {
            dispatch_queue_create(c"dev.zoe.claude-manager.power-events".as_ptr(), ptr::null())
        };
        if queue.is_null() {
            teardown(registration.cast());
            // SAFETY: the port never had a queue, so no callback ever referred to it.
            drop(unsafe { Box::from_raw(registration) });
            return Err(PowerError::Watch(io::Error::other(
                "could not make a queue for sleep notifications",
            )));
        }
        let watch = Self {
            registration,
            queue,
        };
        // SAFETY: `port` and `queue` are live; the watch tears both down when dropped.
        unsafe { IONotificationPortSetDispatchQueue(port, queue) };
        Ok(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the teardown runs on the serial queue, so no delivery is in progress and
        // none follows once the port is destroyed; then nothing refers to the registration.
        unsafe {
            dispatch_sync_f(self.queue, self.registration.cast(), teardown);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.registration));
        }
    }
}

extern "C" fn teardown(context: *mut c_void) {
    // SAFETY: `context` is the live registration, and this runs on its queue.
    let registration = unsafe { &mut *context.cast::<Registration>() };
    // SAFETY: the three were returned by IORegisterForSystemPower and are released here
    // only, in the order IOKit's documentation gives.
    unsafe {
        IODeregisterForSystemPower(&mut registration.notifier);
        IOServiceClose(registration.root);
        IONotificationPortDestroy(registration.port);
    }
}

extern "C" fn deliver(
    refcon: *mut c_void,
    _service: MachPort,
    message: u32,
    argument: *mut c_void,
) {
    if refcon.is_null() {
        return;
    }
    // SAFETY: `refcon` is the registration, alive until the teardown on this same queue.
    let registration = unsafe { &*refcon.cast::<Registration>() };
    match message {
        // Idle sleep is the assertion's business; never veto it here.
        CAN_SYSTEM_SLEEP => allow(registration.root, argument),
        SYSTEM_WILL_SLEEP => {
            registration.dispatcher.will_sleep();
            allow(registration.root, argument);
        }
        SYSTEM_HAS_POWERED_ON => registration.dispatcher.woke(),
        _ => {}
    }
}

/// Without the answer the system waits 30 seconds before sleeping anyway.
fn allow(root: MachPort, argument: *mut c_void) {
    // SAFETY: `root` is the live root domain connection and `argument` the notification id
    // IOKit passed with this message.
    let code = unsafe { IOAllowPowerChange(root, argument as isize) };
    if code != SUCCESS {
        tracing::warn!(error = %IoKitError(code), "could not let the system sleep");
    }
}
