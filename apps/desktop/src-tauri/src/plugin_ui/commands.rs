//! The commands around plugin pages. The main window asks for frame addresses and opens plugin
//! windows; a plugin window's page reaches its own plugin alone, through the identity the shell
//! kept when it opened the window. A plugin's page itself never reaches any command: it is
//! framed, and the bridge in the app's page forwards nothing but `plugin.uiCall`.

use cm_proto::method::{self, Method};
use cm_proto::{ApiError, MAX_PLUGIN_UI_MESSAGE_BYTES, PluginUiCall};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, State, Webview};

use super::address::{Form, PluginAddress, is_entry};
use super::plugin_windows::{self, PluginWindows, WindowPage};
use super::tickets::FrameTickets;
use super::{feed, floating, may_show};
use crate::commands::daemon::check_main;
use crate::link::{DaemonLink, refuse_if_remote};
use crate::operated;

/// The address a frame of this window loads `slug`'s page `entry` from, with the one-time
/// ticket that lets that load through.
#[tauri::command]
pub(crate) fn plugin_frame_url(
    webview: Webview,
    tickets: State<'_, FrameTickets>,
    slug: String,
    entry: String,
) -> Result<String, ApiError> {
    if !may_show(webview.label(), &slug) {
        return Err(ApiError::invalid_request(
            "this window can't show that plugin's pages",
        ));
    }
    let address = PluginAddress::new(&slug, &entry)
        .filter(|address| is_entry(&address.path))
        .ok_or_else(|| ApiError::invalid_request("not a page of a plugin"))?;
    let ticket = tickets.issue(webview.label(), address.clone());
    Ok(address.url(Form::CURRENT, Some(&ticket)))
}

/// Opens one of a plugin's pages in its own window, or brings that window forward.
#[tauri::command]
pub(crate) fn plugin_window_open(
    app: AppHandle,
    webview: Webview,
    page: WindowPage,
) -> Result<(), ApiError> {
    check_main(&webview)?;
    plugin_windows::open(&app, page)
}

/// Starts (or after a reload, restarts) a plugin window's feed: its page's entry, messages,
/// colours and language.
#[tauri::command]
pub(crate) fn plugin_window_feed(
    app: AppHandle,
    webview: Webview,
    windows: State<'_, PluginWindows>,
    link: State<'_, DaemonLink>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), ApiError> {
    let label = webview.label().to_owned();
    if !windows.attach(&label, channel) {
        return Err(not_a_plugin_window());
    }
    feed::prime(app, link.inner().clone(), label);
    Ok(())
}

/// The page of a floating window has painted: the window shows.
#[tauri::command]
pub(crate) fn plugin_window_ready(app: AppHandle, webview: Webview) {
    floating::show(&app, webview.label());
}

/// The person pressed the strip of a floating window: it follows the pointer until they let go.
#[tauri::command]
pub(crate) fn plugin_window_drag(
    webview: Webview,
    windows: State<'_, PluginWindows>,
) -> Result<(), ApiError> {
    check_floating(&webview, &windows)?;
    webview.window().start_dragging().map_err(|error| {
        tracing::debug!(%error, "could not move a floating window");
        ApiError::internal("could not move the window")
    })
}

/// The person closed a floating window with the button in its strip.
#[tauri::command]
pub(crate) fn plugin_window_close(
    webview: Webview,
    windows: State<'_, PluginWindows>,
) -> Result<(), ApiError> {
    check_floating(&webview, &windows)?;
    webview.window().destroy().map_err(|error| {
        tracing::warn!(%error, "could not close a floating window");
        ApiError::internal("could not close the window")
    })
}

/// Sends JSON text from the window's page to its plugin.
#[tauri::command]
pub(crate) async fn plugin_window_call(
    webview: Webview,
    windows: State<'_, PluginWindows>,
    link: State<'_, DaemonLink>,
    json: String,
) -> Result<(), ApiError> {
    let page = windows
        .page(webview.label())
        .ok_or_else(not_a_plugin_window)?;
    refuse_if_remote(webview.app_handle(), method::PluginUiCallSend::NAME)?;
    if json.len() > MAX_PLUGIN_UI_MESSAGE_BYTES {
        return Err(
            ApiError::invalid_request("the message is too large").with_param("field", "json")
        );
    }
    let call = PluginUiCall {
        plugin: page.plugin,
        page: page.page,
        json,
    };
    link.call_typed::<method::PluginUiCallSend>(call).await
}

/// 「斷開」 on the app's bar above the plugin's page: ends the session `grant`, whichever
/// plugin holds it.
#[tauri::command]
pub(crate) async fn plugin_window_end_grant(
    webview: Webview,
    windows: State<'_, PluginWindows>,
    link: State<'_, DaemonLink>,
    grant: String,
) -> Result<(), ApiError> {
    if windows.page(webview.label()).is_none() {
        return Err(not_a_plugin_window());
    }
    operated::end(&link, grant).await
}

fn check_floating(webview: &Webview, windows: &PluginWindows) -> Result<(), ApiError> {
    match windows.page(webview.label()) {
        Some(page) if page.floating.is_some() => Ok(()),
        _ => Err(not_a_plugin_window()),
    }
}

fn not_a_plugin_window() -> ApiError {
    ApiError::invalid_request("this window shows no plugin page")
}
