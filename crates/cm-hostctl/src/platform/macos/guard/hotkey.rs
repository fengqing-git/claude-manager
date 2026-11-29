//! The global stop shortcut, Ctrl+Option+Cmd+., through Carbon's hot keys.
//!
//! A registered hot key is delivered only to us and only for that exact combination; nothing
//! else typed anywhere is seen, so no Input Monitoring or Accessibility permission is needed.
//! The events arrive through the application's event loop (see `super::run_guard`). They
//! go to the event dispatcher rather than the application target so the shortcut also works
//! while the status menu is open.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::PlatformError;

type OsStatus = i32;
type EventTargetRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type EventHandler = unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OsStatus;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetEventDispatcherTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandler,
        type_count: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_handler: *mut EventHandlerRef,
    ) -> OsStatus;
    fn RemoveEventHandler(handler: EventHandlerRef) -> OsStatus;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyId,
        target: EventTargetRef,
        options: u32,
        out_hot_key: *mut EventHotKeyRef,
    ) -> OsStatus;
    fn UnregisterEventHotKey(hot_key: EventHotKeyRef) -> OsStatus;
}

const NO_ERROR: OsStatus = 0;
const EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const EVENT_HOT_KEY_PRESSED: u32 = 5;
/// Carbon modifier bits (`cmdKey`, `optionKey`, `controlKey`).
const COMMAND_KEY: u32 = 1 << 8;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;
/// `kVK_ANSI_Period`.
const PERIOD_KEY: u32 = 0x2F;
const SIGNATURE: u32 = u32::from_be_bytes(*b"CMhc");

/// The registered shortcut; unregistered on drop.
pub(super) struct HotKey {
    hot_key: EventHotKeyRef,
    handler: EventHandlerRef,
    /// Kept alive while the handler may read it through its user data.
    _pressed: Arc<AtomicBool>,
}

impl HotKey {
    /// Registers the shortcut; each press sets `pressed`.
    pub(super) fn register(pressed: Arc<AtomicBool>) -> Result<Self, PlatformError> {
        let types = [EventTypeSpec {
            event_class: EVENT_CLASS_KEYBOARD,
            event_kind: EVENT_HOT_KEY_PRESSED,
        }];
        let mut handler: EventHandlerRef = ptr::null_mut();
        // SAFETY: the dispatcher target always exists; `types` outlives the call (Carbon
        // copies it); the user data points at the AtomicBool `pressed` owns, which this
        // struct keeps alive until Drop removes the handler.
        let status = unsafe {
            InstallEventHandler(
                GetEventDispatcherTarget(),
                on_hot_key,
                types.len(),
                types.as_ptr(),
                Arc::as_ptr(&pressed).cast_mut().cast(),
                &mut handler,
            )
        };
        if status != NO_ERROR {
            return Err(PlatformError::Failed(format!(
                "could not listen for the stop shortcut (error {status})"
            )));
        }
        let mut hot_key: EventHotKeyRef = ptr::null_mut();
        // SAFETY: plain values and a valid out-pointer.
        let status = unsafe {
            RegisterEventHotKey(
                PERIOD_KEY,
                CONTROL_KEY | OPTION_KEY | COMMAND_KEY,
                EventHotKeyId {
                    signature: SIGNATURE,
                    id: 1,
                },
                GetEventDispatcherTarget(),
                0,
                &mut hot_key,
            )
        };
        if status != NO_ERROR {
            // SAFETY: `handler` was installed above and is removed exactly once.
            unsafe { RemoveEventHandler(handler) };
            return Err(PlatformError::Failed(format!(
                "could not register the stop shortcut; another app may use it (error {status})"
            )));
        }
        Ok(Self {
            hot_key,
            handler,
            _pressed: pressed,
        })
    }
}

impl Drop for HotKey {
    fn drop(&mut self) {
        // SAFETY: both were registered in `register` and are released exactly once, the
        // handler before the AtomicBool it reads can be freed.
        unsafe {
            UnregisterEventHotKey(self.hot_key);
            RemoveEventHandler(self.handler);
        }
    }
}

/// Runs on the main thread inside the event loop. Must not unwind into Carbon.
unsafe extern "C" fn on_hot_key(
    _call: EventHandlerCallRef,
    _event: EventRef,
    user_data: *mut c_void,
) -> OsStatus {
    // SAFETY: `user_data` is the AtomicBool `HotKey` keeps alive while this handler is
    // installed.
    let pressed = unsafe { &*user_data.cast::<AtomicBool>() };
    pressed.store(true, Ordering::SeqCst);
    NO_ERROR
}
