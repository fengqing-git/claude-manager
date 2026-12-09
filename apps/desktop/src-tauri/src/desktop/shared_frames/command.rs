//! The page's way to fetch a frame the shell could not post in shared memory.

use cm_proto::ApiError;
use tauri::ipc::Response;
use tauri::{Manager, Webview};

use super::registry::SharedFrames;
use crate::desktop::is_desktop_window;

/// Hands over the frame kept as message `index` of the page's `channel`, once. With `give_up`
/// the page says it could not get a frame, and its window, if that page is still its current
/// one, stays on Tauri's own transfer from
/// then on. Only a desktop window's page may call it (`capabilities/desktop.json`).
#[tauri::command]
pub(crate) fn desktop_frame_fallback(
    webview: Webview,
    channel: u32,
    index: usize,
    give_up: Option<bool>,
) -> Result<Response, ApiError> {
    let label = webview.label();
    let frames = webview
        .try_state::<SharedFrames>()
        .filter(|_| is_desktop_window(label))
        .ok_or_else(|| ApiError::invalid_request("no frames to fetch here"))?;
    if give_up.unwrap_or(false) {
        frames.degrade_current(label, channel);
        return Ok(Response::new(Vec::new()));
    }
    frames
        .take_stashed(label, channel, index)
        .map(Response::new)
        .ok_or_else(|| ApiError::not_found("desktop frame", index))
}
