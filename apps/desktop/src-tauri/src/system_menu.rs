//! Keeps Alt and F10 out of the Windows system menu. That mode runs its own message loop on the
//! main thread, which stops the app's event loop: every terminal stops drawing and an Alt+V paste
//! waits until the next click. The window has no menu bar; Alt+Space still opens the system menu.
#![allow(unsafe_code)]

use tauri::{Runtime, WebviewWindow};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_SYSCOMMAND};

const SUBCLASS_ID: usize = 1;
const SPACE: LPARAM = 0x20;
const COMMAND_MASK: WPARAM = 0xFFF0;

pub(crate) fn keep_keys_out<R: Runtime>(window: &WebviewWindow<R>) {
    let handle = match window.hwnd() {
        Ok(handle) => handle,
        Err(error) => {
            tracing::warn!(%error, "could not reach the window to guard its system menu");
            return;
        }
    };
    // SAFETY: Setup runs on the thread owning this live window; the procedure uses no data.
    let installed = unsafe { SetWindowSubclass(handle.0 as HWND, Some(procedure), SUBCLASS_ID, 0) };
    if installed == 0 {
        tracing::warn!("could not guard the window's system menu");
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_SYSCOMMAND && opened_by_key(wparam, lparam) {
        return 0;
    }
    // SAFETY: These are the arguments this subclass procedure received for the same window.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

fn opened_by_key(command: WPARAM, key: LPARAM) -> bool {
    command & COMMAND_MASK == SC_KEYMENU as WPARAM && key != SPACE
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SC_CLOSE, SC_MOVE};

    #[test]
    fn only_alt_space_may_open_the_menu_from_the_keyboard() {
        assert!(opened_by_key(SC_KEYMENU as WPARAM, 0));
        assert!(opened_by_key(SC_KEYMENU as WPARAM, 'v' as LPARAM));
        assert!(opened_by_key(SC_KEYMENU as WPARAM | 0xF, 0));
        assert!(!opened_by_key(SC_KEYMENU as WPARAM, SPACE));
        assert!(!opened_by_key(SC_CLOSE as WPARAM, 0));
        assert!(!opened_by_key(SC_MOVE as WPARAM, 0));
    }
}
