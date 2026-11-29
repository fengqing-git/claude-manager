//! `HIDIdleTime` of the `IOHIDSystem` service: nanoseconds since the last HID event.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_void};
use std::time::Duration;

use core_foundation_sys::base::{
    CFAllocatorRef, CFGetTypeID, CFIndex, CFRelease, CFTypeRef, kCFAllocatorDefault,
};
use core_foundation_sys::number::{CFNumberGetTypeID, CFNumberGetValue, kCFNumberSInt64Type};
use core_foundation_sys::string::{CFStringCreateWithBytes, CFStringRef, kCFStringEncodingUTF8};

type IoObject = u32;
type MachPort = u32;

/// `kIOMainPortDefault`, which is `MACH_PORT_NULL`.
const MAIN_PORT_DEFAULT: MachPort = 0;
const SERVICE: &[u8] = b"IOHIDSystem\0";
const IDLE_TIME: &str = "HIDIdleTime";

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: MachPort, matching: *mut c_void) -> IoObject;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    fn IOObjectRelease(object: IoObject) -> i32;
}

/// A CoreFoundation object this side owns one reference to.
struct Owned(CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference came from a Create function and is released only here.
        unsafe { CFRelease(self.0) };
    }
}

struct Service(IoObject);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the object came from IOServiceGetMatchingService and is released only here.
        unsafe { IOObjectRelease(self.0) };
    }
}

fn key() -> Option<Owned> {
    let length = CFIndex::try_from(IDLE_TIME.len()).ok()?;
    // SAFETY: the bytes are valid UTF-8 for `length`; the string is copied.
    let string = unsafe {
        CFStringCreateWithBytes(
            kCFAllocatorDefault,
            IDLE_TIME.as_ptr(),
            length,
            kCFStringEncodingUTF8,
            0,
        )
    };
    (!string.is_null()).then(|| Owned(string.cast()))
}

pub(super) fn since_last_input() -> Option<Duration> {
    // SAFETY: the name is NUL-terminated; the dictionary returned is consumed by the lookup.
    let matching = unsafe { IOServiceMatching(SERVICE.as_ptr().cast()) };
    if matching.is_null() {
        return None;
    }
    // SAFETY: `matching` is a fresh dictionary, whose one reference this call takes.
    let service = unsafe { IOServiceGetMatchingService(MAIN_PORT_DEFAULT, matching) };
    if service == 0 {
        return None;
    }
    let service = Service(service);
    let key = key()?;
    // SAFETY: `service` and `key` are live for this synchronous call, which copies the value.
    let value =
        unsafe { IORegistryEntryCreateCFProperty(service.0, key.0.cast(), kCFAllocatorDefault, 0) };
    if value.is_null() {
        return None;
    }
    let value = Owned(value);
    // SAFETY: `value` is a live CoreFoundation object.
    if unsafe { CFGetTypeID(value.0) != CFNumberGetTypeID() } {
        return None;
    }
    let mut nanoseconds: i64 = 0;
    // SAFETY: `value` is a CFNumber, and the out pointer holds an SInt64.
    let is_read = unsafe {
        CFNumberGetValue(
            value.0.cast(),
            kCFNumberSInt64Type,
            (&raw mut nanoseconds).cast(),
        )
    };
    let nanoseconds = u64::try_from(nanoseconds).ok().filter(|_| is_read)?;
    Some(Duration::from_nanos(nanoseconds))
}
