//! Tells the app's pages on Windows whether their window is on screen. A WebView2 page never
//! hears that its window was minimized or hidden unless the app hides the webview along with it.
//! wry and Tauri each did that once and took it back, Tauri because windows came up with a white
//! flash. So only the page hears of it, and its endless motion waits while nobody can see it
//! (`src/lib/pageVisibility.ts`). A window that lost the focus or is behind others is on screen.

/// Kept on the page for whoever looks later, then announced to whoever listens already.
fn script(is_shown: bool) -> String {
    format!(
        "window.__cmWindowShown = {is_shown}; window.dispatchEvent(new Event('cm-window-shown'));"
    )
}

#[cfg(windows)]
pub(crate) use self::windows::plugin;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::{mem, ptr};

    use tauri::plugin::{Builder, TauriPlugin};
    use tauri::webview::PageLoadEvent;
    use tauri::{Webview, Wry};
    use tokio::sync::watch;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Shell::{
        DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, WM_NCDESTROY, WM_WINDOWPOSCHANGED,
    };

    use super::script;

    /// `system_menu` and `window_icon` subclass the same windows, each with its own procedure.
    const SUBCLASS_ID: usize = 3;

    /// Follows the window of every page the app makes, from the moment it exists.
    pub(crate) fn plugin() -> TauriPlugin<Wry> {
        Builder::new("page-sight")
            .on_webview_ready(follow)
            // A page that has just loaded has heard nothing yet. One whose window is not followed
            // never does, and counts as on screen: nobody would take a "no" back.
            .on_page_load(|webview, payload| {
                if payload.event() == PageLoadEvent::Finished
                    && let Ok(window) = webview.window().hwnd()
                    && is_followed(window.0)
                {
                    tell(webview, is_on_screen(window.0));
                }
            })
            .build()
    }

    /// Tauri calls this on the main thread, which owns the window, as a subclass needs.
    fn follow(webview: Webview<Wry>) {
        let window = match webview.window().hwnd() {
            Ok(window) => window.0,
            Err(error) => {
                tracing::warn!(%error, window = webview.label(), "could not reach a window to follow whether it is on screen");
                return;
            }
        };
        let (shown, mut heard) = watch::channel(is_on_screen(window));
        if !keep_current(window, shown) {
            tracing::warn!(
                window = webview.label(),
                "could not follow whether a window is on screen"
            );
            return;
        }
        // Not from the window procedure, which may run in the middle of one of Tauri's calls.
        // Ends with the window, which takes the sender with it.
        tauri::async_runtime::spawn(async move {
            while heard.changed().await.is_ok() {
                let is_shown = *heard.borrow_and_update();
                tell(&webview, is_shown);
            }
        });
    }

    fn tell(webview: &Webview<Wry>, is_shown: bool) {
        if let Err(error) = webview.eval(script(is_shown)) {
            tracing::debug!(%error, window = webview.label(), "could not tell a page whether its window is on screen");
        }
    }

    /// Neither hidden nor minimized. Windows does not say when others cover a window, so one
    /// behind them counts.
    fn is_on_screen(window: HWND) -> bool {
        // SAFETY: both only read a window's state; a handle that is no longer a window gives 0.
        unsafe { IsWindowVisible(window) != 0 && IsIconic(window) == 0 }
    }

    /// Keeps `shown` current for as long as `window` lives. On the window's own thread; false
    /// when it could not start.
    fn keep_current(window: HWND, shown: watch::Sender<bool>) -> bool {
        let kept = Box::into_raw(Box::new(shown));
        // SAFETY: a window of this thread's; the procedure frees the box when the window goes.
        let is_installed = unsafe {
            SetWindowSubclass(
                window,
                Some(procedure),
                SUBCLASS_ID,
                kept.expose_provenance(),
            )
        };
        if is_installed == 0 {
            // SAFETY: the subclass never took the box, so this is still its only owner.
            drop(unsafe { Box::from_raw(kept) });
        }
        is_installed != 0
    }

    fn is_followed(window: HWND) -> bool {
        let mut data = 0;
        // SAFETY: only reads whether this module's subclass is on the window.
        unsafe { GetWindowSubclass(window, Some(procedure), SUBCLASS_ID, &mut data) != 0 }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        data: usize,
    ) -> LRESULT {
        let shown = ptr::with_exposed_provenance_mut::<watch::Sender<bool>>(data);
        match message {
            // Comes after a window was shown, hidden, minimized or restored, whoever did it.
            WM_WINDOWPOSCHANGED => {
                let is_shown = is_on_screen(window);
                // SAFETY: the box `keep_current` gave this subclass, there until the window goes.
                unsafe { &*shown }.send_if_modified(|was| mem::replace(was, is_shown) != is_shown);
            }
            // SAFETY: the window's last message, on its thread: the subclass comes off first, so
            // nothing reaches the box after it is freed.
            WM_NCDESTROY => unsafe {
                RemoveWindowSubclass(window, Some(procedure), SUBCLASS_ID);
                drop(Box::from_raw(shown));
            },
            _ => {}
        }
        // SAFETY: these are the arguments this subclass procedure received for the same window.
        unsafe { DefSubclassProc(window, message, wparam, lparam) }
    }

    #[cfg(test)]
    mod tests {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE,
            ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        };

        use super::*;

        /// A hidden window that never takes the focus. Layered but given no content, it is never
        /// drawn either, not even minimized.
        fn window() -> HWND {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            // SAFETY: a system class by its NUL-terminated name; no parent, menu or creation data.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    ptr::null(),
                    WS_OVERLAPPEDWINDOW,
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
            window
        }

        #[test]
        fn a_window_is_on_screen_unless_it_is_hidden_or_minimized() {
            let window = window();
            let (shown, mut heard) = watch::channel(is_on_screen(window));
            assert!(!is_followed(window));
            assert!(keep_current(window, shown));
            assert!(is_followed(window));
            assert!(!*heard.borrow_and_update());
            for (command, is_shown) in [
                (SW_SHOWNOACTIVATE, true),
                (SW_SHOWMINNOACTIVE, false),
                (SW_SHOWNOACTIVATE, true),
                (SW_HIDE, false),
                (SW_SHOWNOACTIVATE, true),
            ] {
                // SAFETY: a window of this thread's; none of these activates it.
                unsafe { ShowWindow(window, command) };
                assert!(heard.has_changed().unwrap(), "{command}");
                assert_eq!(*heard.borrow_and_update(), is_shown, "{command}");
            }
            // SAFETY: this thread made the window, and nothing else destroys it.
            unsafe { DestroyWindow(window) };
            assert!(
                heard.has_changed().is_err(),
                "the sender outlived its window"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = include_str!("../../src/lib/pageVisibility.ts");

    #[test]
    fn the_page_reads_what_the_shell_writes() {
        assert_eq!(
            script(false),
            "window.__cmWindowShown = false; window.dispatchEvent(new Event('cm-window-shown'));"
        );
        assert!(script(true).starts_with("window.__cmWindowShown = true;"));
        assert!(PAGE.contains("window.__cmWindowShown === false"));
        assert!(PAGE.contains("'cm-window-shown'"));
    }
}
