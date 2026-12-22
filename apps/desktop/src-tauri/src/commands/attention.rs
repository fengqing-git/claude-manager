//! What the window wants the person to notice while they look elsewhere: how many tasks need
//! them (the Dock badge), and that something new does (one bounce of the Dock icon). While the
//! app has no Dock icon (`dock`), the menu bar extra carries the count instead and nothing
//! bounces. What there is to say comes as a card in the corner of the screen (`notice_window`).

use tauri::AppHandle;

use crate::{dock, native, window};

/// The badge reads the same to the person beyond this.
const MAX_BADGE: u32 = 9_999;

/// The Dock badge: `count` tasks that need the person, none for `null` or 0.
#[tauri::command]
pub(crate) fn attention_badge(app: AppHandle, count: Option<u32>) {
    let count = count
        .filter(|count| *count > 0)
        .map(|count| count.min(MAX_BADGE));
    if let Some(main) = window::main_window(&app)
        && let Err(error) = main.set_badge_count(count.map(i64::from))
    {
        tracing::debug!(%error, "could not badge the Dock icon");
    }
    native::set_unseen(&app, count.unwrap_or(0));
}

/// Something happened the person should look at.
#[tauri::command]
pub(crate) fn attention_request(app: AppHandle) {
    if !dock::is_hidden(&app) {
        window::ask_for_attention(&app);
    }
}
