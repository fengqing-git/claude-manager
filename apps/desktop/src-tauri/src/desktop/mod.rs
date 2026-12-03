//! 桌面版: Anthropic's Linux Claude Desktop in an account's Linux (`docs/claude-desktop.md`),
//! and the account's Google Chrome there, an app of its own beside it.
//! A display program there streams each Linux window's pixels and takes its input over the
//! daemon's `desktop.open` stream; here every Linux toplevel becomes a native window whose
//! page (`desktop.html`) draws it. Everything Linux sends is checked (`engine`), and only the
//! person's own recent input lets it copy to the clipboard or open a link.

mod bucket;
mod caret;
pub(crate) mod commands;
mod engine;
mod files;
mod frame_stats;
mod frames;
mod gate;
#[cfg(target_os = "macos")]
pub(crate) mod helper;
mod host_clipboard;
mod icon;
pub(crate) mod icon_store;
mod input;
mod native;
mod open_path;
mod outbox;
pub(crate) mod picker;
mod session;
mod sessions;
mod status;
mod surfaces;
mod transport;
mod violation;
pub(crate) mod wanted;

use tauri::{AppHandle, Manager, Runtime};

pub(crate) use self::icon_store::DesktopIcons;
pub(crate) use self::native::is_desktop_window;
pub(crate) use self::sessions::DesktopSessions;

/// The language the Mac helper app, which lacks Claude Manager's settings, shows its desktop
/// pages in; the main app goes by `NativeState`.
#[cfg(target_os = "macos")]
pub(crate) struct PageLanguage(pub(crate) cm_model::Language);

/// A desktop window's page started loading (again): what it drew is gone.
pub(crate) fn page_started<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if is_desktop_window(label)
        && let Some(sessions) = app.try_state::<DesktopSessions>()
    {
        sessions.page_started(label);
    }
}

/// Development only: with `CM_DESKTOP_DEV_SOCKET`, opens the session served there at launch,
/// so the windows can be checked without an account or a daemon.
pub(crate) fn open_development_session(app: &AppHandle) {
    let is_set = cm_client::env_override(cm_client::EnvOverride::DesktopDevSocket)
        .is_some_and(|path| !path.is_empty());
    if !is_set {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (Some(sessions), Some(link)) = (
            app.try_state::<DesktopSessions>(),
            app.try_state::<crate::link::DaemonLink>(),
        ) else {
            return;
        };
        let key = status::AppKey::claude(cm_model::InstanceId::generate());
        if let Err(error) = sessions.open(&app, &link, key).await {
            tracing::warn!(code = %error.code, "the development desktop session did not open");
        }
    });
}

/// Windows: a pinned taskbar icon of an account's desktop app started this program, or a second
/// copy that handed its arguments over, with `--desktop <account>`: the account's desktop app
/// opens as the 桌面版 button opens it. False when the arguments ask for nothing of the kind.
#[cfg(windows)]
pub(crate) fn open_relaunched(app: &AppHandle, args: &[String]) -> bool {
    let Some(instance) = native::taskbar::relaunch_instance(args) else {
        return false;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (Some(sessions), Some(link)) = (
            app.try_state::<DesktopSessions>(),
            app.try_state::<crate::link::DaemonLink>(),
        ) else {
            return;
        };
        // Right after Claude Desktop was closed its session may still be ending; the click on
        // the pinned icon waits for it rather than being lost.
        let key = status::AppKey::claude(instance);
        for _ in 0..RELAUNCH_ATTEMPTS {
            match sessions.open(&app, &link, key).await {
                Err(error) if error.code == cm_proto::ErrorCode::Busy => {
                    tokio::time::sleep(RELAUNCH_RETRY).await;
                }
                Err(error) => {
                    tracing::info!(code = %error.code, "a pinned desktop app did not open");
                    return;
                }
                Ok(()) => return,
            }
        }
        tracing::info!("a pinned desktop app did not open: its last session kept ending");
    });
    true
}

/// How long a pinned relaunch waits for a session that is still ending: up to 10 seconds.
#[cfg(windows)]
const RELAUNCH_ATTEMPTS: u32 = 20;
#[cfg(windows)]
const RELAUNCH_RETRY: std::time::Duration = std::time::Duration::from_millis(500);

/// The app quits: every desktop session ends with it.
pub(crate) fn shut_down<R: Runtime>(app: &AppHandle<R>) {
    if let Some(sessions) = app.try_state::<DesktopSessions>() {
        sessions.shut_down();
    }
}
