//! The window's lifecycle: its first paint, showing it, and quitting.

use cm_proto::ApiError;
use tauri::{AppHandle, WebviewWindow};

use crate::{lifecycle, window};

/// The main window's page painted its first frame; the hidden window can appear.
#[tauri::command]
pub(crate) fn app_ready(app: AppHandle, window: WebviewWindow) {
    if window.label() == window::MAIN {
        lifecycle::painted(&app);
    }
}

/// The quit dialog's decision: quit now, leaving the accounts running, or stop them all
/// first. Returns only on failure; on success the app is gone.
#[tauri::command]
pub(crate) async fn app_quit(app: AppHandle, stop_all: bool) -> Result<(), ApiError> {
    lifecycle::quit(&app, stop_all).await
}

#[tauri::command]
pub(crate) fn window_show(app: AppHandle) {
    window::reveal(&app);
}
