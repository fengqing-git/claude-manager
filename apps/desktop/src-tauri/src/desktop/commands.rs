//! The desktop app's commands. The main window opens sessions and reads their statuses (see
//! `capabilities/main.json`); each desktop window's page uses the rest for its own toplevel
//! only, under `capabilities/desktop.json`. The shell names the window, never the page.

use std::time::Duration;

use cm_desktop_wire::WindowId;
use cm_model::InstanceId;
use cm_proto::ApiError;
use serde::Serialize;
use serde_json::Value;
#[cfg(target_os = "macos")]
use tauri::Manager;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, State, Webview};
use tokio::sync::oneshot;

use super::frame_stats::PageTiming;
use super::host_clipboard;
use super::input::{self, WindowCommand};
use super::session::Command;
use super::sessions::DesktopSessions;
use super::status::DesktopStatus;
use crate::commands::daemon::{check_main, check_started};
use crate::link::DaemonLink;

/// What a page learns when it attaches. `top_inset`: the strip above Linux's window that the
/// page draws as a drag region (macOS's traffic lights sit in it), in logical pixels.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Attached {
    platform: &'static str,
    window: WindowId,
    top_inset: u32,
}

pub(super) const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else {
    "windows"
};

/// Opens Claude Desktop in the account, or brings its windows to the front.
#[tauri::command]
pub(crate) async fn desktop_open(
    webview: Webview,
    app: AppHandle,
    link: State<'_, DaemonLink>,
    sessions: State<'_, DesktopSessions>,
    instance: String,
) -> Result<(), ApiError> {
    check_started(&webview)?;
    let instance: InstanceId = instance
        .parse()
        .map_err(|_| ApiError::invalid_request("desktop_open needs an account id"))?;
    // macOS: the account's own helper app, with its own Dock icon (`helper`).
    #[cfg(target_os = "macos")]
    if let Some(helpers) = app.try_state::<super::helper::DesktopHelpers>()
        && helpers.is_available()
    {
        let language = app.state::<crate::native::NativeState>().language();
        return helpers.open(&app, instance, language).await;
    }
    sessions.open(&app, &link, instance).await
}

/// Closes the account's Claude Desktop as quitting it from one of its windows does, and answers
/// once it is over; `busy` when it is still closing after `sessions::CLOSE_LIMIT`.
#[tauri::command]
pub(crate) async fn desktop_close(
    webview: Webview,
    app: AppHandle,
    sessions: State<'_, DesktopSessions>,
    instance: String,
) -> Result<(), ApiError> {
    check_main(&webview)?;
    let instance: InstanceId = instance
        .parse()
        .map_err(|_| ApiError::invalid_request("desktop_close needs an account id"))?;
    // macOS: the account's helper app runs it; a development session runs here.
    #[cfg(target_os = "macos")]
    if let Some(helpers) = app.try_state::<super::helper::DesktopHelpers>()
        && helpers.is_available()
    {
        helpers.close(instance).await?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    sessions.close(instance).await
}

#[tauri::command]
pub(crate) fn desktop_statuses(
    webview: Webview,
    app: AppHandle,
    sessions: State<'_, DesktopSessions>,
) -> Result<Vec<DesktopStatus>, ApiError> {
    check_main(&webview)?;
    let statuses = sessions.statuses();
    #[cfg(target_os = "macos")]
    let statuses = match app.try_state::<super::helper::DesktopHelpers>() {
        Some(helpers) => statuses.into_iter().chain(helpers.statuses()).collect(),
        None => statuses,
    };
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    Ok(statuses)
}

/// The page of a desktop window starts listening on `channel`.
#[tauri::command]
pub(crate) async fn desktop_window_attach(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    channel: Channel<InvokeResponseBody>,
) -> Result<Attached, ApiError> {
    let route = sessions.route(webview.label())?;
    let (reply, attached) = oneshot::channel();
    route
        .send(Command::Attach {
            toplevel: route.toplevel,
            channel,
            reply,
        })
        .await?;
    if !attached.await.unwrap_or(false) {
        return Err(ApiError::not_found("desktop window", route.toplevel));
    }
    Ok(Attached {
        platform: PLATFORM,
        window: route.toplevel,
        top_inset: super::native::TOP_INSET,
    })
}

/// The page took in the frame `serial` of surface `id`. Only for the smoothness statistics,
/// read leniently so they can never keep a frame from being answered: `work` (µs) how long
/// taking it in took; `paintSerial` the surface's previous frame and `paint` (µs) from the
/// page's answer to it until it was drawn, null when it never was.
#[tauri::command]
pub(crate) async fn desktop_frame_done(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    id: WindowId,
    serial: u64,
    work: Option<Value>,
    paint: Option<Value>,
    paint_serial: Option<Value>,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    route
        .send(Command::FrameDone {
            toplevel: route.toplevel,
            id,
            serial,
            page: page_timing(work.as_ref(), paint.as_ref(), paint_serial.as_ref()),
        })
        .await
}

/// The page's own times, when they are plausible: anything beyond a minute is not a frame's.
fn page_timing(
    work: Option<&Value>,
    paint: Option<&Value>,
    paint_serial: Option<&Value>,
) -> Option<PageTiming> {
    const MAX_MICROS: u64 = 60_000_000;
    let micros = |value: &Value| {
        value
            .as_u64()
            .filter(|micros| *micros <= MAX_MICROS)
            .map(Duration::from_micros)
    };
    let work = micros(work?)?;
    let paint = match (paint_serial.and_then(Value::as_u64), paint) {
        (None, _) => None,
        (Some(serial), None | Some(Value::Null)) => Some((serial, None)),
        (Some(serial), Some(value)) => Some((serial, Some(micros(value)?))),
    };
    Some(PageTiming { work, paint })
}

#[cfg(test)]
mod timing_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_pages_times_and_drops_what_is_malformed() {
        let ms = Duration::from_millis;
        let read = |work: Value, paint: Value, serial: Value| {
            page_timing(Some(&work), Some(&paint), Some(&serial))
        };
        assert_eq!(
            read(json!(3000), json!(7000), json!(4)),
            Some(PageTiming {
                work: ms(3),
                paint: Some((4, Some(ms(7))))
            })
        );
        assert_eq!(
            read(json!(3000), Value::Null, json!(4)),
            Some(PageTiming {
                work: ms(3),
                paint: Some((4, None))
            })
        );
        assert_eq!(
            read(json!(3000), json!(7000), Value::Null),
            Some(PageTiming {
                work: ms(3),
                paint: None
            })
        );
        for (work, paint) in [
            (json!(-1), json!(1)),
            (json!(1.5), json!(1)),
            (json!("3"), json!(1)),
            (json!(61_000_000), json!(1)),
            (json!(3000), json!("x")),
        ] {
            assert_eq!(read(work, paint, json!(4)), None);
        }
        assert_eq!(page_timing(None, None, None), None);
    }
}

#[tauri::command]
pub(crate) async fn desktop_input(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    events: Value,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    let events = input::decode(events)?;
    let (reply, done) = oneshot::channel();
    route
        .send(Command::Input {
            toplevel: route.toplevel,
            events,
            reply,
        })
        .await?;
    done.await.map_err(|_| ApiError::disconnected())?
}

/// ⌘V or Ctrl+V in a focused desktop window: this computer's clipboard (text, an image, or
/// copied files) goes to Linux, then the keystroke. Nothing else ever reads the clipboard for
/// Linux. Files that must be sent first are on their way when this returns.
#[tauri::command]
pub(crate) async fn desktop_paste(
    webview: Webview,
    app: AppHandle,
    sessions: State<'_, DesktopSessions>,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    if !crate::focus::has_focus(&webview.window()) {
        return Err(ApiError::invalid_request(
            "only a focused desktop window can paste",
        ));
    }
    let pasted = host_clipboard::read(&app).await?;
    // An empty clipboard pastes nothing.
    if pasted.is_empty() {
        return Ok(());
    }
    let (reply, done) = oneshot::channel();
    route
        .send(Command::Paste {
            toplevel: route.toplevel,
            pasted,
            reply,
        })
        .await?;
    done.await.map_err(|_| ApiError::disconnected())?
}

/// ⌘W, ⌘M and ⌘Q, which the page leaves to this computer.
#[tauri::command]
pub(crate) async fn desktop_window_command(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    command: Value,
) -> Result<(), ApiError> {
    let route = sessions.route(webview.label())?;
    let command: WindowCommand = serde_json::from_value(command)
        .map_err(|_| ApiError::invalid_request("the window command is close, minimize or quit"))?;
    route
        .send(Command::Window {
            toplevel: route.toplevel,
            command,
        })
        .await
}
