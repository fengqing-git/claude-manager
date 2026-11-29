//! The notification-area icon and its menu.

#![allow(unsafe_code)]

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetSystemMetrics, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, PostMessageW, SM_MENUDROPALIGNMENT, SetForegroundWindow, SetMenuDefaultItem,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTALIGN, TPM_RIGHTBUTTON,
    TrackPopupMenuEx, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR};

use super::icon::Icon;
use crate::platform::GuardView;

/// Message the shell posts for clicks on the icon.
pub(in crate::platform::windows) const CALLBACK_MESSAGE: u32 =
    windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub(in crate::platform::windows) const ICON_ID: u32 = 1;
const STATUS_ITEM: usize = 1;
const STOP_ITEM: usize = 2;

pub(super) struct Tray<'a> {
    window: HWND,
    icon: &'a Icon,
    is_shown: bool,
}

impl<'a> Tray<'a> {
    pub(super) fn new(window: HWND, icon: &'a Icon) -> Self {
        Self {
            window,
            icon,
            is_shown: false,
        }
    }

    /// Adds the icon, or refreshes its tooltip. Fails quietly while Explorer is not
    /// running; the shell's TaskbarCreated broadcast brings us back here.
    pub(super) fn show(&mut self, status: &str) {
        let data = self.data(status);
        if self.is_shown {
            // SAFETY: `data` is a fully initialized NOTIFYICONDATAW with its size.
            if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
                return;
            }
        }
        // SAFETY: as above.
        self.is_shown = unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool();
        if self.is_shown {
            // SAFETY: as above; version 4 gives anchor coordinates with each click.
            let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
        } else {
            tracing::warn!("the notification area is not available yet");
        }
    }

    /// After Explorer restarts, the old icon is gone.
    pub(super) fn forget(&mut self) {
        self.is_shown = false;
    }

    fn data(&self, status: &str) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP,
            uCallbackMessage: CALLBACK_MESSAGE,
            hIcon: self.icon.handle(),
            szTip: tip(status),
            ..Default::default()
        };
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        data
    }
}

impl Drop for Tray<'_> {
    fn drop(&mut self) {
        if self.is_shown {
            let data = self.data("");
            // SAFETY: removes our own icon, identified by window and id.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        }
    }
}

/// Shows the menu at `(x, y)`: the status, greyed, then the stop item. True when the
/// user chose stop.
pub(super) fn choose_stop(window: HWND, view: &GuardView, x: i32, y: i32) -> bool {
    // SAFETY: a menu we create, show modally on our window, and destroy below.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return false;
    };
    let status = HSTRING::from(view.status.as_str());
    let stop = HSTRING::from(view.stop_label.as_str());
    // SAFETY: the strings outlive the calls (the menu copies them); `window` is ours.
    let chosen = unsafe {
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, STATUS_ITEM, &status);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, STOP_ITEM, &stop);
        let _ = SetMenuDefaultItem(menu, STOP_ITEM as u32, 0);
        // The menu only closes on an outside click when its owner is in the foreground.
        let _ = SetForegroundWindow(window);
        let horizontal = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
            TPM_RIGHTALIGN
        } else {
            TPM_LEFTALIGN
        };
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | horizontal;
        let chosen = TrackPopupMenuEx(menu, flags.0, x, y, window, None);
        // Documented companion of the SetForegroundWindow above, so a second click works.
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen
    };
    chosen.0 == STOP_ITEM as i32
}

/// The tooltip as the fixed buffer the shell wants, cut short without splitting a
/// surrogate pair, always NUL-terminated.
fn tip(status: &str) -> [u16; 128] {
    let mut buffer = [0u16; 128];
    let mut length = 0;
    for character in status.chars() {
        let mut units = [0u16; 2];
        let units = character.encode_utf16(&mut units);
        if length + units.len() > buffer.len() - 1 {
            break;
        }
        buffer[length..length + units.len()].copy_from_slice(units);
        length += units.len();
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::wide::from_wide;

    #[test]
    fn fits_the_tooltip_without_splitting_characters() {
        assert_eq!(
            from_wide(&tip("Claude 正在操作 (Test1)")),
            "Claude 正在操作 (Test1)"
        );
        let long = "😀".repeat(100);
        let cut = tip(&long);
        assert_eq!(cut[127], 0);
        assert_eq!(from_wide(&cut), "😀".repeat(63));
    }
}
