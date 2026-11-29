//! Console modes and input for a relayed session on Windows.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{
    ERROR_OPERATION_ABORTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError,
};
use windows_sys::Win32::System::Console::{
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, ReadConsoleW, STD_HANDLE,
    STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
};

use super::console_text::Utf16Input;

const READ_UNITS: usize = 4096;

#[derive(Clone, Copy)]
struct SavedModes {
    input: Option<u32>,
    output: Option<u32>,
}

static SAVED: Mutex<Option<SavedModes>> = Mutex::new(None);

fn console_handle(which: STD_HANDLE) -> Option<HANDLE> {
    // SAFETY: Reading a standard handle has no preconditions; the result is checked.
    let handle = unsafe { GetStdHandle(which) };
    (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(handle)
}

fn console_mode(handle: HANDLE) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: handle is a live standard handle and mode is writable DWORD storage.
    (unsafe { GetConsoleMode(handle, &mut mode) } != 0).then_some(mode)
}

fn set_console_mode(handle: HANDLE, mode: u32) -> bool {
    // SAFETY: handle is a live standard handle; a rejected mode changes nothing.
    unsafe { SetConsoleMode(handle, mode) != 0 }
}

/// Lets keys reach the session as terminal sequences and its output be interpreted as such.
/// Only this console's own modes change; `leave` puts back exactly what was there.
pub(super) fn enter() {
    let Ok(mut saved) = SAVED.lock() else {
        return;
    };
    if saved.is_some() {
        return;
    }
    let input = console_handle(STD_INPUT_HANDLE).and_then(|handle| {
        let mode = console_mode(handle)?;
        set_console_mode(handle, mode | ENABLE_VIRTUAL_TERMINAL_INPUT).then_some(mode)
    });
    let output = console_handle(STD_OUTPUT_HANDLE).and_then(|handle| {
        let mode = console_mode(handle)?;
        let enabled = mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        // A bare line feed must not return the cursor, as on a Unix terminal. Consoles older
        // than Windows 10 1809 refuse that flag but still handle terminal sequences.
        (set_console_mode(handle, enabled | DISABLE_NEWLINE_AUTO_RETURN)
            || set_console_mode(handle, enabled))
        .then_some(mode)
    });
    *saved = Some(SavedModes { input, output });
}

pub(super) fn leave() {
    let Ok(mut saved) = SAVED.lock() else {
        return;
    };
    let Some(modes) = saved.take() else {
        return;
    };
    if let (Some(mode), Some(handle)) = (modes.input, console_handle(STD_INPUT_HANDLE)) {
        set_console_mode(handle, mode);
    }
    if let (Some(mode), Some(handle)) = (modes.output, console_handle(STD_OUTPUT_HANDLE)) {
        set_console_mode(handle, mode);
    }
}

/// Reads raw console keys. `std::io::Stdin` treats Ctrl-Z as end of input, which would stop
/// all further typing in the session instead of delivering the key.
pub(crate) struct ConsoleInput {
    handle: HANDLE,
    text: Utf16Input,
    units: Vec<u16>,
}

// SAFETY: The console input handle is process-wide and only used by the owning reader thread.
unsafe impl Send for ConsoleInput {}

impl ConsoleInput {
    pub(crate) fn open() -> Option<Self> {
        let handle = console_handle(STD_INPUT_HANDLE)?;
        console_mode(handle)?;
        Some(Self {
            handle,
            text: Utf16Input::default(),
            units: vec![0; READ_UNITS],
        })
    }

    pub(crate) fn read(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let mut read = 0;
            // SAFETY: Clearing the thread's last error has no preconditions.
            unsafe { SetLastError(0) };
            // SAFETY: units holds READ_UNITS writable u16 values for the duration of the call;
            // read is writable, and no read control structure is used.
            let succeeded = unsafe {
                ReadConsoleW(
                    self.handle,
                    self.units.as_mut_ptr().cast::<c_void>(),
                    READ_UNITS as u32,
                    &mut read,
                    std::ptr::null(),
                )
            };
            if succeeded == 0 {
                return Err(io::Error::last_os_error());
            }
            // A console control event ends a read with nothing in it.
            // SAFETY: Reading the thread's last error has no preconditions.
            if read == 0 && unsafe { GetLastError() } == ERROR_OPERATION_ABORTED {
                continue;
            }
            if read == 0 {
                continue;
            }
            let bytes = self.text.push(&self.units[..read as usize]);
            if !bytes.is_empty() {
                return Ok(bytes);
            }
        }
    }
}
