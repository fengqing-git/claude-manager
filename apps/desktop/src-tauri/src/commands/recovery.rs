//! The way out of the startup gate when the background service does not answer. None of these
//! needs it: the shell restarts it, shows the logs, and gathers diagnostics on its own. Sending
//! a report stays with the daemon, the only program that holds the account server's tokens.

use cm_proto::ApiError;
use tauri::{AppHandle, Manager, State, Webview};
use tauri_plugin_opener::OpenerExt as _;

use crate::commands::daemon::{check_main, check_started};
use crate::diagnostics::{self, Facts};
use crate::error::ShellError;
use crate::link::DaemonLink;
use crate::paths::ShellPaths;

/// Stops the background service (asked first; from outside only once it is verified as this
/// app's own, run by this person) and starts it again. Running accounts stop. Returns once
/// the app is connected to the new one, or has had time to be.
#[tauri::command]
pub(crate) async fn daemon_restart(
    webview: Webview,
    link: State<'_, DaemonLink>,
) -> Result<(), ApiError> {
    check_started(&webview)?;
    link.restart_daemon().await
}

/// Opens the folder with the daemon's logs and `gui.log` in Finder or File Explorer.
#[tauri::command]
pub(crate) fn logs_reveal(webview: Webview, app: AppHandle) -> Result<(), ApiError> {
    check_main(&webview)?;
    let folder = diagnostics::log_folder()?;
    // A folder the shell names itself, never one the page sends; a link could lead anywhere.
    if !diagnostics::is_plain_folder(&folder) {
        return Err(ApiError::new(
            cm_proto::ErrorCode::NotFound,
            "there is no logs folder yet",
        ));
    }
    let folder = folder
        .into_os_string()
        .into_string()
        .map_err(|_| ApiError::internal("the logs folder's path is not valid UTF-8"))?;
    app.opener()
        .open_path(folder, None::<&str>)
        .map_err(|source| {
            ShellError::Open {
                what: "the logs folder",
                source,
            }
            .into()
        })
}

/// Diagnostic text gathered without the background service, already masked.
#[tauri::command]
pub(crate) async fn diagnostics_collect(
    webview: Webview,
    app: AppHandle,
    link: State<'_, DaemonLink>,
) -> Result<String, ApiError> {
    check_main(&webview)?;
    let paths =
        cm_client::Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
    let daemon = cm_client::find_daemon(&paths).await;
    let gui_log_dir = ShellPaths::from_env()
        .log_dir
        .or_else(|| app.path().app_log_dir().ok());
    let facts = Facts {
        app_version: app.package_info().version.to_string(),
        app_id: app.config().identifier.clone(),
        system: String::new(),
        arch: std::env::consts::ARCH,
        home: cm_client::user_home_dir().ok(),
        paths,
        gui_log_dir,
        connection: link.state(),
        daemon,
        daemon_program: link.daemon_program().map(ToOwned::to_owned),
    };
    let text = tokio::task::spawn_blocking(move || {
        let facts = Facts {
            system: cm_client::os_version(),
            ..facts
        };
        diagnostics::render(&facts)
    })
    .await
    .map_err(ShellError::from)?;
    tracing::info!(
        bytes = text.len(),
        "gathered diagnostics without the background service"
    );
    Ok(text)
}
