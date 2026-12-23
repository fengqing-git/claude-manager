//! What the window tells the menu bar.

use tauri::AppHandle;

use crate::menu;

/// Whether the account on screen has a closed conversation to open again.
#[tauri::command]
pub(crate) fn menu_can_reopen(app: AppHandle, can_reopen: bool) {
    menu::set_can_reopen(&app, can_reopen);
}
