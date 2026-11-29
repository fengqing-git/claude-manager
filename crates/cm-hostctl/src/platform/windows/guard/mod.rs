//! The guard: a tray icon saying Claude is in control, and Ctrl+Alt+Shift+. to stop it.

#![allow(unsafe_code)]

mod icon;
mod tray;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_OEM_PERIOD,
};
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, RegisterClassExW, RegisterWindowMessageW, SetTimer, TranslateMessage, WM_APP,
    WM_CONTEXTMENU, WM_HOTKEY, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows::core::{Error, PCWSTR, w};

use self::icon::Icon;
use self::tray::Tray;
use super::{dpi, error};
use crate::platform::{GuardView, PlatformError};

#[cfg(test)]
pub(super) use self::tray::{CALLBACK_MESSAGE as TRAY_CALLBACK, ICON_ID as TRAY_ICON_ID};

pub(super) const WINDOW_CLASS: PCWSTR = w!("ClaudeManagerHostControlGuard");
const HOTKEY_ID: i32 = 1;
const TIMER_ID: usize = 1;
const POLL_MS: u32 = 250;
/// Our window procedure re-posts shell notifications as these, so the loop sees them
/// whether the shell posted or sent the original.
const TRAY_EVENT: u32 = WM_APP + 10;
const TASKBAR_RESTARTED: u32 = WM_APP + 11;
/// NIN_SELECT | NINF_KEY: the icon chosen with the keyboard.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// The id of the shell's "TaskbarCreated" broadcast, registered at start.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub(crate) fn run_guard(
    views: Receiver<GuardView>,
    stop: Box<dyn Fn() + Send>,
) -> Result<(), PlatformError> {
    dpi::become_dpi_aware();
    // Nothing to show until the first view; a sender gone before that means we are done.
    let Ok(mut view) = views.recv() else {
        return Ok(());
    };
    let icon = Icon::stop_badge()?;
    let window = GuardWindow::create()?;
    let mut tray = Tray::new(window.0, &icon);
    tray.show(&view.status);
    let _hotkey = Hotkey::register(window.0);
    // SAFETY: a timer on our window, killed when the window is destroyed.
    if unsafe { SetTimer(Some(window.0), TIMER_ID, POLL_MS, None) } == 0 {
        return Err(error::last_error("starting the guard's timer"));
    }
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid out pointer; null window means the whole thread.
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        match result.0 {
            0 => break,
            -1 => return Err(error::last_error("waiting for the guard's messages")),
            _ => {}
        }
        match message.message {
            WM_TIMER if message.wParam.0 == TIMER_ID => match drain(&views, &mut view) {
                Drained::Unchanged => {}
                Drained::Changed => tray.show(&view.status),
                Drained::Disconnected => break,
            },
            WM_HOTKEY if message.wParam.0 == HOTKEY_ID as usize => stop(),
            TRAY_EVENT => {
                let event = (message.lParam.0 & 0xFFFF) as u32;
                if [WM_CONTEXTMENU, NIN_SELECT, NIN_KEYSELECT].contains(&event) {
                    // Version 4 icons send the anchor point in wParam.
                    let x = i32::from((message.wParam.0 & 0xFFFF) as u16 as i16);
                    let y = i32::from(((message.wParam.0 >> 16) & 0xFFFF) as u16 as i16);
                    if tray::choose_stop(window.0, &view, x, y) {
                        stop();
                    }
                }
            }
            TASKBAR_RESTARTED => {
                tray.forget();
                tray.show(&view.status);
            }
            _ => {}
        }
        // SAFETY: dispatching the message we just received.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Drained {
    Unchanged,
    Changed,
    Disconnected,
}

/// Takes every pending view, keeping the latest.
fn drain(views: &Receiver<GuardView>, current: &mut GuardView) -> Drained {
    let mut drained = Drained::Unchanged;
    loop {
        match views.try_recv() {
            Ok(view) => {
                if view != *current {
                    *current = view;
                    drained = Drained::Changed;
                }
            }
            Err(TryRecvError::Empty) => return drained,
            Err(TryRecvError::Disconnected) => return Drained::Disconnected,
        }
    }
}

/// A hidden top-level window: the tray needs one to post to and to own its menu, and a
/// message-only window would miss the shell's TaskbarCreated broadcast.
struct GuardWindow(HWND);

impl GuardWindow {
    fn create() -> Result<Self, PlatformError> {
        let class = WINDOW_CLASS;
        // SAFETY: a null name asks for this executable's module, which lives as long as
        // the process.
        let module = unsafe { GetModuleHandleW(None) }
            .map_err(|failure| error::failed("starting the guard", &failure))?;
        let instance = HINSTANCE(module.0);
        let description = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        };
        // SAFETY: the class name is static and the procedure lives for the program.
        if unsafe { RegisterClassExW(&description) } == 0 {
            let failure = Error::from_thread();
            if failure.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error::failed("starting the guard", &failure));
            }
        }
        // SAFETY: registers a shell broadcast name; no pointers kept.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        TASKBAR_CREATED.store(taskbar_created, Ordering::Relaxed);
        // SAFETY: a window of the class registered above, never shown, destroyed on drop.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("Claude Manager"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|failure| error::failed("starting the guard", &failure))?;
        Ok(Self(window))
    }
}

impl Drop for GuardWindow {
    fn drop(&mut self) {
        // SAFETY: our window, destroyed once on the thread that created it; this also
        // ends its timer.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
    let forwarded = if message == tray::CALLBACK_MESSAGE {
        Some(TRAY_EVENT)
    } else if taskbar_created != 0 && message == taskbar_created {
        Some(TASKBAR_RESTARTED)
    } else {
        None
    };
    if let Some(forwarded) = forwarded {
        // SAFETY: posting to our own live window.
        let _ = unsafe { PostMessageW(Some(window), forwarded, wparam, lparam) };
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else, with the arguments we were given.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// The global stop shortcut, Ctrl+Alt+Shift+., unregistered on drop.
struct Hotkey(Option<HWND>);

impl Hotkey {
    fn register(window: HWND) -> Self {
        let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        // SAFETY: registers for our own window.
        match unsafe {
            RegisterHotKey(
                Some(window),
                HOTKEY_ID,
                modifiers,
                u32::from(VK_OEM_PERIOD.0),
            )
        } {
            Ok(()) => Self(Some(window)),
            Err(failure) => {
                // Another app holds the combination; the tray menu still stops everything.
                tracing::warn!(%failure, "could not register Ctrl+Alt+Shift+. to stop");
                Self(None)
            }
        }
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        if let Some(window) = self.0 {
            // SAFETY: undoes our own registration.
            let _ = unsafe { UnregisterHotKey(Some(window), HOTKEY_ID) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    fn view(status: &str) -> GuardView {
        GuardView {
            status: status.to_owned(),
            stop_label: "Stop".to_owned(),
        }
    }

    #[test]
    fn keeps_the_latest_view_and_notices_the_sender_leaving() {
        let (sender, views) = mpsc::channel();
        let mut current = view("a");
        assert_eq!(drain(&views, &mut current), Drained::Unchanged);
        sender.send(view("a")).unwrap();
        assert_eq!(drain(&views, &mut current), Drained::Unchanged);
        sender.send(view("b")).unwrap();
        sender.send(view("c")).unwrap();
        assert_eq!(drain(&views, &mut current), Drained::Changed);
        assert_eq!(current, view("c"));
        drop(sender);
        assert_eq!(drain(&views, &mut current), Drained::Disconnected);
    }
}
