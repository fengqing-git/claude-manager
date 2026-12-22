//! Windows: the notice window has the shape of its cards, so clicks beside them reach what is
//! there; and it is never in front but while the person writes in it. Coordinates are physical
//! pixels of the virtual screen (the app is per-monitor aware). Its styles are changed here and
//! not through tao, which writes all of them again and hides a window it has not shown itself.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, Ordering};

use tauri::WebviewWindow;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller3;
use windows::core::Interface;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow,
    SetForegroundWindow, SetWindowLongPtrW, USER_DEFAULT_SCREEN_DPI, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

use crate::on_top::geometry::{Rect, Screen};
use crate::on_top::{self, Layer};

/// The notice window, while there is one. Tauri would ask the main thread for it at every look.
static OWN: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
/// The window in front before the notice window was: the keyboard goes back there.
static BEFORE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

fn hwnd(window: &WebviewWindow) -> Option<HWND> {
    window.hwnd().ok().map(|handle| handle.0)
}

/// The monitor the main window is on, or was before it was closed or minimized.
pub(super) fn whereabouts(main: &WebviewWindow) -> Option<Rect> {
    on_top::windows::monitor_of(hwnd(main)?)
}

/// `screen` as the page in `window` counts on it: Windows' text size (設定 › 協助工具) makes
/// everything in a WebView2 larger, beside the monitor's own scale.
pub(super) fn page_screen(window: Option<&WebviewWindow>, screen: &Screen) -> Screen {
    Screen {
        scale: screen.scale * window.and_then(text_scale).unwrap_or(1.0),
        ..*screen
    }
}

fn text_scale(window: &WebviewWindow) -> Option<f64> {
    // SAFETY: a window of this thread's.
    let dpi = unsafe { GetDpiForWindow(hwnd(window)?) };
    let scale = Rc::new(Cell::new(None));
    let page = Rc::clone(&scale);
    on_this_thread(window, move |controller| {
        let mut value = 0.0;
        // SAFETY: the controller belongs to this live webview, on its own thread.
        let known = unsafe {
            controller
                .cast::<ICoreWebView2Controller3>()
                .and_then(|controller| controller.RasterizationScale(&mut value))
        };
        page.set(known.ok().map(|()| value));
    });
    let monitor = f64::from(dpi) / f64::from(USER_DEFAULT_SCREEN_DPI);
    let text = scale.get()? / monitor;
    // Moments after a move to another monitor the two speak of different ones.
    (1.0..=2.25).contains(&text).then_some(text)
}

/// Runs `look` with the window's WebView2 before this returns: on the main thread, where the
/// webview lives, Tauri does at once what it is asked.
fn on_this_thread(
    window: &WebviewWindow,
    look: impl FnOnce(webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller) + 'static,
) {
    struct Here<T>(T);
    // SAFETY: made and used on the main thread alone (above).
    unsafe impl<T> Send for Here<T> {}
    impl<T> Here<T> {
        fn into_inner(self) -> T {
            self.0
        }
    }
    let look = Here(look);
    let asked = window.with_webview(move |webview| look.into_inner()(webview.controller()));
    if let Err(error) = asked {
        tracing::debug!(%error, "could not reach the notice window's page");
    }
}

/// On the main thread: makes the hidden window ready to show at `frame`. It does not hear of the
/// keyboard: somebody has to look (`keyboard_is_here`).
pub(super) fn adopt(window: &WebviewWindow, frame: Rect, _: Box<dyn Fn(bool)>) {
    if let Some(hwnd) = hwnd(window) {
        OWN.store(hwnd, Ordering::SeqCst);
        // Neither on the taskbar nor among the windows Alt+Tab goes through, and so on every
        // virtual desktop.
        // SAFETY: a window of this thread's.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let style = (style | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        }
    }
    // Twice: on a monitor of another scale tao first makes it as large as it was.
    on_top::move_to(window, frame);
    on_top::move_to(window, frame);
}

pub(super) fn show(window: &WebviewWindow, frame: Rect) {
    look_in_front();
    on_top::show_at(window, frame, Layer::Display);
}

pub(super) fn move_to(window: &WebviewWindow, frame: Rect) {
    on_top::move_to(window, frame);
    on_top::move_to(window, frame);
}

pub(super) fn hide(window: &WebviewWindow) {
    give_keyboard_back(window);
    on_top::hide(window);
}

pub(super) fn frame(window: &WebviewWindow) -> Option<Rect> {
    on_top::frame(window)
}

pub(super) fn before_close(_: Option<&WebviewWindow>) {
    OWN.store(ptr::null_mut(), Ordering::SeqCst);
}

/// Gives the window the shape of `parts`, counted from its top left corner. Everywhere else it
/// neither shows nor is in the way.
pub(super) fn shape(window: &WebviewWindow, parts: &[Rect]) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    // SAFETY: regions made here; the system keeps the one the window takes, and the others are
    // deleted.
    unsafe {
        let whole = CreateRectRgn(0, 0, 0, 0);
        for part in parts {
            let part = CreateRectRgn(
                part.x.floor() as i32,
                part.y.floor() as i32,
                (part.x + part.width).ceil() as i32,
                (part.y + part.height).ceil() as i32,
            );
            CombineRgn(whole, whole, part, RGN_OR);
            DeleteObject(part);
        }
        if SetWindowRgn(hwnd, whole, 1) == 0 {
            tracing::debug!("could not shape the notice window");
            DeleteObject(whole);
        }
    }
}

/// Its shape says where it takes clicks.
pub(super) fn take_clicks(_: bool) {}

/// The person went into a field of the page: the window comes in front.
pub(super) fn take_keyboard(window: &WebviewWindow) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    look_in_front();
    bring_to_front(hwnd);
    if let Err(error) = AsRef::<tauri::Webview>::as_ref(window).set_focus() {
        tracing::debug!(%error, "could not give the notice window's page the keyboard");
    }
}

/// The window that was in front before is again.
pub(super) fn give_keyboard_back(_: &WebviewWindow) {
    if !look_in_front() {
        return;
    }
    let before = BEFORE.load(Ordering::SeqCst);
    // SAFETY: any value is accepted; false for a window that is gone.
    if !before.is_null() && unsafe { IsWindow(before) } != 0 {
        bring_to_front(before);
    }
}

fn bring_to_front(hwnd: HWND) {
    // SAFETY: a window's handle; it may refuse.
    if unsafe { SetForegroundWindow(hwnd) } != 0 {
        return;
    }
    // Windows lets a program in the background do this only while it shares its input with the
    // one in front.
    // SAFETY: plain calls on the window in front and this thread, detached again below.
    unsafe {
        let front = GetWindowThreadProcessId(GetForegroundWindow(), ptr::null_mut());
        let own = GetCurrentThreadId();
        let is_attached = front != own && AttachThreadInput(own, front, 1) != 0;
        SetForegroundWindow(hwnd);
        if is_attached {
            AttachThreadInput(own, front, 0);
        }
    }
}

/// Whether the window has the keyboard, which it takes with every click. Any thread.
pub(super) fn keyboard_is_here(_: &WebviewWindow) -> Option<bool> {
    Some(look_in_front())
}

/// Whether the window is the one in front. Another one that is, is remembered.
fn look_in_front() -> bool {
    // SAFETY: takes nothing; null while nothing is in front.
    let front = unsafe { GetForegroundWindow() };
    if front.is_null() {
        return false;
    }
    let is_own = front == OWN.load(Ordering::SeqCst);
    if !is_own {
        BEFORE.store(front, Ordering::SeqCst);
    }
    is_own
}

/// Whether a mouse button is down. Any thread.
pub(super) fn is_pressed() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .into_iter()
        // SAFETY: a key code; the sign says that it is down.
        .any(|button| unsafe { GetAsyncKeyState(i32::from(button)) } < 0)
}

/// Whether nobody would see a card, or it would come up over a game, a film or a presentation.
/// This app's own window filling the screen is neither.
pub(super) fn is_away() -> bool {
    let mut state = 0;
    // SAFETY: a valid out pointer.
    if unsafe { SHQueryUserNotificationState(&mut state) } < 0 {
        return false;
    }
    match state {
        QUNS_NOT_PRESENT => true,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE => !is_own_in_front(),
        _ => false,
    }
}

fn is_own_in_front() -> bool {
    let mut process = 0;
    // SAFETY: the window in front, if any, and a valid out pointer.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == std::process::id()
}
