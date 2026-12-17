//! The main window. It appears once the interface has painted, hides instead of closing (the
//! accounts and the daemon keep running), and comes back from the Dock, the menu bar extra,
//! or a second launch. Showing and hiding run on the main thread, where the Dock icon follows
//! them (`dock`).

use tauri::{AppHandle, Manager, Runtime, UserAttentionType, WebviewWindow, WindowEvent};

use crate::{dock, lifecycle};

pub(crate) const MAIN: &str = "main";

pub(crate) fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window(MAIN)
}

/// Shows the window without taking focus. An app the person opened is already in front, and
/// one launched in the background (a login item, `open -g`) stays behind.
pub(crate) fn show<R: Runtime>(app: &AppHandle<R>) {
    on_main_thread(app, |app| {
        let Some(window) = main_window(app) else {
            return;
        };
        dock::before_show(app);
        lifecycle::shown(app);
        if let Err(error) = window.show() {
            tracing::warn!(%error, "could not show the window");
        }
    });
}

/// Brings the window to the front with focus, in answer to something the person did. During a
/// login launch that stays in the background, not before the page first paints.
pub(crate) fn reveal<R: Runtime>(app: &AppHandle<R>) {
    if !lifecycle::holds_reveal(app) {
        reveal_now(app);
    }
}

/// [`reveal`] whether or not the page has painted.
pub(crate) fn reveal_now<R: Runtime>(app: &AppHandle<R>) {
    on_main_thread(app, |app| {
        let Some(window) = main_window(app) else {
            return;
        };
        dock::before_show(app);
        lifecycle::shown(app);
        let shown = window
            .unminimize()
            .and_then(|()| window.show())
            .and_then(|()| window.set_focus());
        if let Err(error) = shown {
            tracing::warn!(%error, "could not show the window");
        }
        // Windows keeps an app a background program opened from taking the focus: the window is
        // seen all the same, and its taskbar button flashes.
        #[cfg(windows)]
        if !crate::focus::has_focus(&window.as_ref().window()) {
            crate::on_top::windows::raise(&window);
            ask_for_attention(app);
        }
    });
}

/// One bounce of the Dock icon, or a flash of the taskbar button.
pub(crate) fn ask_for_attention<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = main_window(app)
        && let Err(error) = window.request_user_attention(Some(UserAttentionType::Informational))
    {
        tracing::debug!(%error, "could not ask for attention");
    }
}

/// Runs `task` on the main thread: at once there, else next in its queue.
fn on_main_thread<R: Runtime>(app: &AppHandle<R>, task: fn(&AppHandle<R>)) {
    let handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || task(&handle)) {
        tracing::warn!(%error, "could not reach the main thread");
    }
}

pub(crate) fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = main_window(app) {
        hide_window(&window);
    }
}

/// Closing the window only hides it.
pub(crate) fn hide_on_close<R: Runtime>(window: &WebviewWindow<R>) {
    let target = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            hide_window(&target);
        }
    });
}

/// Closing `window` quits the app, for a launch that started nothing it would keep running.
pub(crate) fn quit_on_close<R: Runtime>(window: &WebviewWindow<R>) {
    let app = window.app_handle().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { .. } = event {
            app.exit(0);
        }
    });
}

fn hide_window<R: Runtime>(window: &WebviewWindow<R>) {
    // A hidden full-screen window would leave an empty Space behind.
    let is_full_screen = window.is_fullscreen().unwrap_or(false);
    if is_full_screen && let Err(error) = window.set_fullscreen(false) {
        tracing::warn!(%error, "could not leave full screen");
    }
    match window.hide() {
        Ok(()) => dock::main_window_closed(window.app_handle(), is_full_screen),
        Err(error) => tracing::warn!(%error, "could not hide the window"),
    }
}

/// Opts out of AppKit's automatic window tabs, which would add tab items to the menus of
/// this single-window app.
#[cfg(target_os = "macos")]
pub(crate) fn disable_automatic_tabbing() {
    if let Some(main_thread) = objc2::MainThreadMarker::new() {
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, main_thread);
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn disable_automatic_tabbing() {}
