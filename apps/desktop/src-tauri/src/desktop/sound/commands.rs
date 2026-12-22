//! What a desktop window's page says about sound (`capabilities/desktop.json`). A linked
//! window's page may say it too, and nothing comes of it: sound stays on the computer whose
//! account it is.

use cm_proto::ApiError;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{State, Webview};

use crate::desktop::session::Command;
use crate::desktop::sessions::DesktopSessions;

/// The page can play the app's sound, which comes on `channel`, never on the frames' one.
#[tauri::command]
pub(crate) async fn desktop_sound_attach(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    route
        .send(Command::SoundAttach {
            toplevel: route.toplevel,
            channel,
        })
        .await
}

/// The page took in the sound before `position`, and it is heard `delay_ms` after it came.
#[tauri::command]
pub(crate) async fn desktop_sound_report(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    position: u64,
    delay_ms: u32,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    route
        .send(Command::SoundReport {
            toplevel: route.toplevel,
            position,
            delay_ms,
        })
        .await
}

/// The mute button: for all windows of the app, and for the next time it opens.
#[tauri::command]
pub(crate) async fn desktop_sound_mute(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    muted: bool,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    route.send(Command::SoundMute { muted }).await
}
