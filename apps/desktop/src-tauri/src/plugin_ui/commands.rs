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
use super::{feed, may_show};
use crate::commands::daemon::check_main;
use crate::link::{DaemonLink, refuse_if_remote};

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

fn not_a_plugin_window() -> ApiError {
    ApiError::invalid_request("this window shows no plugin page")
}
