//! A hidden top-level window of the test's own thread, for checking what the shell and the
//! window keep. The system's static class leaves `WM_SETICON` and `WM_GETICON` to
//! `DefWindowProcW`, as a frame does, and needs no class of the test's own.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_OVERLAPPED};

pub(super) struct TestWindow(HWND);

impl TestWindow {
    pub(super) fn new() -> Self {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a system class by its NUL-terminated name; no parent, menu or creation data.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                ptr::null(),
                WS_OVERLAPPED,
                0,
                0,
                64,
                64,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
        Self(window)
    }

    pub(super) fn raw(&self) -> *mut c_void {
        self.0
    }

    /// Destroys the window now, as closing it would.
    pub(super) fn destroy(self) {
        drop(self);
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: this thread made the window, and nothing else destroys it.
        unsafe { DestroyWindow(self.0) };
    }
}
