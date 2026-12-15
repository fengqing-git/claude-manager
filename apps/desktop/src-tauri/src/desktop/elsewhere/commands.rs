//! The person's answer to the main window's question: take the app over here, or leave it where
//! it is (see `capabilities/main.json`).

use cm_model::{DesktopApp, InstanceId};
use cm_proto::ApiError;
use tauri::{AppHandle, Manager, State, Webview};
use tokio::time::Instant;

use super::pages::PendingPages;
use super::quit::quit_there;
use crate::commands::daemon::{check_main, check_started};
use crate::desktop::commands::open_here;
use crate::desktop::sessions::{self, DesktopSessions};
use crate::desktop::status::{AppKey, DesktopStatus, Phase};
use crate::link::DaemonLink;

/// Opens an app of the account here that another app shows (`app`: Claude Desktop when left
/// out): it quits there first, as quitting it from its own menu does, and a page that waited
/// for Chrome then opens in it. `busy` with `reason: not_closed` when it stays open there.
#[tauri::command]
pub(crate) async fn desktop_take_over(
    webview: Webview,
    handle: AppHandle,
    link: State<'_, DaemonLink>,
    pages: State<'_, PendingPages>,
    instance: String,
    app: Option<DesktopApp>,
) -> Result<(), ApiError> {
    check_started(&webview)?;
    let key = key_of("desktop_take_over", &instance, app)?;
    tracing::info!(instance = %key.instance, app = %key.app, "taking the desktop app over from another app");
    let confirmed = Instant::now();
    super::when_free(
        key.app,
        || quit_there(&link, key),
        || open_where_admitted(&handle, &link, key),
    )
    .await?;
    if key.app.is_claude() {
        return Ok(());
    }
    if let Some((method, params)) = pages.take(key.instance, confirmed)
        && let Err(error) = link.call(method, params).await
    {
        tracing::info!(code = %error.code, "the page that waited for Google Chrome did not open");
    }
    Ok(())
}

/// The person leaves an app of the account where another app shows it: the refusal's status
/// goes, so no window asks about it again, and so does a page that waited for Chrome.
#[tauri::command]
pub(crate) fn desktop_dismiss(
    webview: Webview,
    handle: AppHandle,
    sessions: State<'_, DesktopSessions>,
    pages: State<'_, PendingPages>,
    instance: String,
    app: Option<DesktopApp>,
) -> Result<(), ApiError> {
    check_main(&webview)?;
    let key = key_of("desktop_dismiss", &instance, app)?;
    let in_shell = leave_there(&sessions, &pages, key);
    // macOS: a helper that was refused keeps the refusal too.
    #[cfg(target_os = "macos")]
    let in_helper = handle
        .try_state::<crate::desktop::helper::DesktopHelpers>()
        .is_some_and(|helpers| helpers.forget_refusal(key));
    #[cfg(not(target_os = "macos"))]
    let in_helper = false;
    if in_shell || in_helper {
        sessions::emit_to_main(&handle, &DesktopStatus::new(key, Phase::Closed));
    }
    Ok(())
}

/// What waited for the person's answer goes once they leave `key`'s app where it is: the
/// refusal (true when the shell held it), and a page that waited for Chrome.
pub(in crate::desktop) fn leave_there(
    sessions: &DesktopSessions,
    pages: &PendingPages,
    key: AppKey,
) -> bool {
    if !key.app.is_claude() {
        pages.forget(key.instance);
    }
    sessions.forget_refusal(key)
}

/// As [`open_here`], answering once the daemon let the app open or refused it: a helper starting
/// on macOS hears that only after it answered.
pub(in crate::desktop) async fn open_where_admitted(
    handle: &AppHandle,
    link: &DaemonLink,
    key: AppKey,
) -> Result<(), ApiError> {
    let sessions = handle.state::<DesktopSessions>();
    open_here(handle, link, &sessions, key).await?;
    #[cfg(target_os = "macos")]
    if let Some(helpers) = handle.try_state::<crate::desktop::helper::DesktopHelpers>()
        && helpers.is_available(key.app)
    {
        return helpers.admission(key).await;
    }
    Ok(())
}

fn key_of(command: &str, instance: &str, app: Option<DesktopApp>) -> Result<AppKey, ApiError> {
    let instance: InstanceId = instance
        .parse()
        .map_err(|_| ApiError::invalid_request(format!("{command} needs an account id")))?;
    Ok(AppKey::new(instance, app.unwrap_or_default()))
}
