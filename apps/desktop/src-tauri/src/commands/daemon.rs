//! The daemon bridge: requests passed through unchanged, the event feed, and the state of
//! the connection. Only the main window reaches the daemon.

use cm_proto::ApiError;
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, State, Webview};

use crate::link::{ConnectionState, DaemonLink};
use crate::{update, window};

#[tauri::command]
pub(crate) async fn rpc(
    webview: Webview,
    link: State<'_, DaemonLink>,
    method: String,
    params: Value,
) -> Result<Value, ApiError> {
    check_started(&webview)?;
    // A page for an account's Google Chrome may open Chrome here first.
    let outcome = match crate::desktop::pages::page_method(&method) {
        Some(page) => crate::desktop::pages::open(webview.app_handle(), &link, page, params).await,
        None => link.call(&method, params).await,
    };
    if let Err(error) = &outcome {
        tracing::debug!(method, code = %error.code, "a request from a window failed");
    }
    outcome
}

/// Starts (or, after a reload, restarts) the main window's event feed. It begins with a
/// snapshot.
#[tauri::command]
pub(crate) fn events_subscribe(
    webview: Webview,
    link: State<'_, DaemonLink>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), ApiError> {
    check_started(&webview)?;
    link.subscribe(webview.label(), channel);
    Ok(())
}

#[tauri::command]
pub(crate) fn connection_state(link: State<'_, DaemonLink>) -> ConnectionState {
    link.state()
}

/// The main window of a launch that started: one refused outside the Applications folder must
/// not reach, start or replace a background service.
pub(crate) fn check_started(webview: &Webview) -> Result<(), ApiError> {
    check_main(webview)?;
    webview
        .app_handle()
        .state::<update::LaunchGate>()
        .refuse_if_blocked()
}

/// Capabilities already keep other windows out; this refuses them again if one slips past.
pub(crate) fn check_main(webview: &Webview) -> Result<(), ApiError> {
    if webview.label() == window::MAIN {
        Ok(())
    } else {
        Err(ApiError::invalid_request(
            "this window can't reach the background service",
        ))
    }
}
