//! Installing an update the daemon downloaded and verified. This replaces the app and the
//! daemon themselves, so it is the shell's job. On macOS it checks the new app before anything
//! stops, stops the accounts and the daemon (the daemon must be gone before its program file is
//! replaced, or it loses Keychain access), hands over to a detached helper, and quits; moving the
//! app into the Applications folder works the same way. On Windows the setup program does the
//! replacing: the app starts it with administrator rights first, so declining changes nothing,
//! then stops the daemon, hands over, and quits.
//! The interface has already asked whether running accounts may stop. A downloaded patch that
//! doesn't make a bundle that checks out (macOS), or whose setup program finds that it doesn't
//! fit the installation (Windows, `windows_patch`), gives way to the whole release, once: the
//! daemon downloads it while the window shows the download, and that installs (`whole`).

pub(crate) mod gate;
#[cfg(target_os = "macos")]
mod gate_service;
#[cfg(any(windows, test))]
mod handover;
#[cfg(target_os = "macos")]
mod location;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_patch;
#[cfg(any(windows, test))]
mod outcome;
#[cfg(target_os = "macos")]
mod relocate;
#[cfg(test)]
#[cfg(target_os = "macos")]
mod test_bundles;
#[cfg(target_os = "macos")]
mod translocation;
#[cfg(any(target_os = "macos", windows, test))]
mod whole;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod windows_patch;

use std::path::PathBuf;
use std::sync::OnceLock;

#[cfg(not(windows))]
use cm_proto::UpdateFile;
use cm_proto::{ApiError, ErrorCode, method};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::link::{self, DaemonLink};
#[cfg(target_os = "macos")]
use whole::whole_release;

pub(crate) use gate::LaunchGate;

/// How installing goes, for the interface; only Windows reports it (`{stage}`).
#[cfg(windows)]
const INSTALL_EVENT: &str = "cm://update-install";
/// How long the window says the app won't reopen by itself before it quits; the setup program
/// waits for it far longer.
#[cfg(windows)]
const NO_REOPEN_NOTICE: std::time::Duration = std::time::Duration::from_secs(6);

/// How the last update ended, shown once by the app that runs afterwards (Windows).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum UpdateOutcome {
    /// This app is the version the update installed.
    Updated { version: String },
    /// The update to `version` stopped at `stage` (`app_running`, `in_use`, `runtime`, …);
    /// `changed` says whether files in the installation folder had begun to change.
    Failed {
        version: String,
        stage: String,
        changed: bool,
        detail: String,
    },
}

/// Installs the downloaded update and relaunches. Returns only on failure.
#[tauri::command]
pub(crate) async fn update_install(app: AppHandle) -> Result<(), ApiError> {
    app.state::<LaunchGate>().refuse_if_blocked()?;
    // The update is for the other computer, whose own app installs it.
    link::refuse_if_remote(&app, "installing an update")?;
    install(app).await
}

/// How the last update ended, when this launch hasn't shown it yet.
#[tauri::command]
pub(crate) fn update_outcome() -> Option<UpdateOutcome> {
    static OUTCOME: OnceLock<Option<UpdateOutcome>> = OnceLock::new();
    OUTCOME.get_or_init(last_outcome).clone()
}

/// Why the update could not be put next to the app. A patch that doesn't apply gives way to
/// the whole release; anything else stops the update.
#[cfg(not(windows))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum Staging {
    Patch(ApiError),
    Other(ApiError),
}

#[cfg(not(windows))]
impl Staging {
    fn into_error(self) -> ApiError {
        match self {
            Self::Patch(error) | Self::Other(error) => error,
        }
    }
}

#[cfg(not(windows))]
async fn install(app: AppHandle) -> Result<(), ApiError> {
    let link = app.state::<DaemonLink>().inner().clone();
    let file = link.call_typed::<method::UpdateFileGet>(()).await?;
    tracing::info!(version = %file.version, patch = file.patch_from.is_some(), "installing an update");
    let prepared = match prepare(&file) {
        Ok(prepared) => prepared,
        Err(Staging::Patch(error)) => {
            tracing::warn!(code = %error.code, error = %error.message, "the patch did not apply; downloading the whole update");
            let whole = whole_release(&link).await?;
            prepare(&whole).map_err(Staging::into_error)?
        }
        Err(Staging::Other(error)) => return Err(error),
    };
    replace_and_quit(&app, &link, prepared).await
}

#[cfg(not(any(target_os = "macos", windows)))]
async fn whole_release(_link: &DaemonLink) -> Result<UpdateFile, ApiError> {
    Err(failed("this system can't install updates"))
}

/// macOS: copies the app into the Applications folder and reopens it from there, so it can
/// update itself. Returns only on failure.
#[tauri::command]
pub(crate) async fn app_move_to_applications(app: AppHandle) -> Result<(), ApiError> {
    link::refuse_if_remote(&app, "moving the app")?;
    move_to_applications(app).await
}

#[cfg(target_os = "macos")]
async fn move_to_applications(app: AppHandle) -> Result<(), ApiError> {
    if app.state::<LaunchGate>().is_blocked() {
        return gate::settle(&app).await;
    }
    let link = app.state::<DaemonLink>().inner().clone();
    tracing::info!("moving the app to the Applications folder");
    // Copying the bundle takes seconds.
    let settled = tauri::async_runtime::spawn_blocking(relocate::prepare)
        .await
        .map_err(|error| failed(&format!("the move stopped: {error}")))??;
    match settled {
        relocate::Settle::Move(prepared) => replace_and_quit(&app, &link, prepared).await,
        // The same or a newer version is there already: it opens instead, and takes over the
        // background service as any newer version does.
        relocate::Settle::Open(bundle) => {
            relocate::open_after_quit(&bundle)?;
            app.exit(0);
            Ok(())
        }
    }
}

#[cfg(not(target_os = "macos"))]
async fn move_to_applications(_app: AppHandle) -> Result<(), ApiError> {
    Err(failed("only the Mac app moves itself"))
}

/// Where the app runs from, for the interface to suggest moving it; `None` when that doesn't
/// apply.
#[tauri::command]
pub(crate) async fn app_location(app: AppHandle) -> Option<AppLocation> {
    // One for another computer's daemon is a development build that never moves.
    if link::refuse_if_remote(&app, "moving the app").is_err() {
        return None;
    }
    current_location()
}

#[cfg(target_os = "macos")]
use location::AppLocation;

#[cfg(target_os = "macos")]
fn current_location() -> Option<AppLocation> {
    let location = location::Location::current()?;
    let plan = relocate::plan_move(&location, std::path::Path::new(location::APPLICATIONS));
    Some(location.view(&plan))
}

/// Only the Mac app runs from a place it may not be able to change.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, serde::Serialize)]
pub(crate) enum AppLocation {}

#[cfg(not(target_os = "macos"))]
fn current_location() -> Option<AppLocation> {
    None
}

/// Stops the accounts and the daemon, hands over to the helper that puts `prepared` in place,
/// and quits.
#[cfg(not(windows))]
async fn replace_and_quit(
    app: &AppHandle,
    link: &DaemonLink,
    prepared: Prepared,
) -> Result<(), ApiError> {
    let handed_over = match link.stop_daemon().await {
        Ok(()) => {
            tracing::info!("the background service stopped; handing over to the installer");
            prepared.hand_over()
        }
        Err(error) => {
            prepared.discard();
            Err(error)
        }
    };
    if let Err(error) = handed_over {
        tracing::error!(code = %error.code, "could not replace the app; carrying on");
        link.resume();
        return Err(error);
    }
    app.exit(0);
    Ok(())
}

/// Windows: the setup program first, while nothing has stopped yet; once it runs, the update
/// goes ahead even if stopping the daemon here fails, as the setup program stops it too and
/// replaces nothing while anything from the installation folder still runs. A patch's setup
/// program stages its files before the app quits; one that doesn't fit gives way to the whole
/// release right away, and a patch is tried once per version (`windows_patch`).
#[cfg(windows)]
async fn install(app: AppHandle) -> Result<(), ApiError> {
    let stage = |stage: &'static str| emit_stage(&app, stage);
    let link = app.state::<DaemonLink>().inner().clone();
    stage("preparing");
    let mut file = link.call_typed::<method::UpdateFileGet>(()).await?;
    let records = records_dir().ok_or_else(|| failed("the data folder is unavailable"))?;
    if file.patch_from.is_some() && windows_patch::tried(&records, &file.version) {
        tracing::info!(version = %file.version, "this version's patch was tried before; installing the whole update");
        stage("downloadingWhole");
        file = whole::whole_release(&link).await?;
    }
    let mut prepared = windows::prepare(&file)?;
    tracing::info!(version = %prepared.version(), patch = prepared.is_patch(), "installing an update");
    let (started, mut installer) = start_installer(&app, prepared).await?;
    prepared = started;
    if prepared.is_patch() {
        if let Err(error) = windows_patch::mark_tried(&records, prepared.version()) {
            tracing::warn!(%error, "could not note that this version's patch was tried");
        }
        stage("applying");
        let progress = prepared.wait_until_staged(&installer).await;
        tracing::info!(?progress, "the patch's setup program");
        match progress {
            windows_patch::Progress::Staged => {}
            // It goes on by itself; its record says how it ended.
            windows_patch::Progress::Waiting => {
                tracing::warn!("the patch's setup program is still preparing; handing over");
            }
            windows_patch::Progress::PatchFailed { detail } => {
                tracing::warn!(%detail, "the patch does not fit this installation; installing the whole update");
                acknowledge(&prepared);
                stage("downloadingWhole");
                let whole = whole::whole_release(&link).await?;
                let (started, whole_installer) =
                    start_installer(&app, windows::prepare(&whole)?).await?;
                prepared = started;
                installer = whole_installer;
            }
            windows_patch::Progress::Failed {
                stage: at,
                changed,
                detail,
            } => {
                acknowledge(&prepared);
                return Err(
                    failed(&format!("the setup program stopped at {at}: {detail}"))
                        .with_param("stage", at)
                        .with_param("changed", if changed { "1" } else { "0" }),
                );
            }
            windows_patch::Progress::Ended => {
                acknowledge(&prepared);
                return Err(failed(
                    "the setup program ended before the update was ready",
                ));
            }
        }
    }
    tracing::info!(
        installer = installer.id(),
        "the setup program runs; handing over"
    );
    if let Err(error) = prepared.hand_over(installer.id()) {
        // The setup program goes on and waits for this app to quit; only reopening is lost, so
        // the window says so, long enough to read, before the app quits.
        tracing::error!(error = %error.message, "the app won't reopen by itself after the update");
        stage("stoppingWithoutReopen");
        tokio::time::sleep(NO_REOPEN_NOTICE).await;
    } else {
        stage("stopping");
    }
    if let Err(error) = link.stop_daemon().await {
        tracing::warn!(code = %error.code, "the background service did not stop; the setup program stops it");
    }
    app.exit(0);
    Ok(())
}

/// Asks for administrator rights and starts `prepared`'s setup program.
#[cfg(windows)]
async fn start_installer(
    app: &AppHandle,
    prepared: windows::Prepared,
) -> Result<(windows::Prepared, cm_platform::ElevatedProcess), ApiError> {
    emit_stage(app, "elevating");
    let owner = crate::window::main_window(app)
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |hwnd| hwnd.0 as isize);
    let language = app.state::<crate::native::NativeState>().language();
    let (prepared, started) = tauri::async_runtime::spawn_blocking(move || {
        let started = prepared.start_installer(language, owner);
        (prepared, started)
    })
    .await
    .map_err(|error| failed(&format!("could not start the setup program: {error}")))?;
    let installer = started.inspect_err(|error| {
        tracing::warn!(code = %error.code, error = %error.message, "the setup program did not start");
    })?;
    Ok((prepared, installer))
}

/// The app dealt with how this attempt ended while it ran: the next launch doesn't show it.
#[cfg(windows)]
fn acknowledge(prepared: &windows::Prepared) {
    if let Err(error) = outcome::acknowledge_attempt(prepared.records(), prepared.attempt()) {
        tracing::warn!(%error, "could not note that the update's outcome was shown");
    }
}

#[cfg(windows)]
fn emit_stage(app: &AppHandle, stage: &'static str) {
    use tauri::Emitter;

    if let Err(error) = app.emit_to(crate::window::MAIN, INSTALL_EVENT, InstallStage { stage }) {
        tracing::debug!(%error, "could not tell the window how installing goes");
    }
}

#[cfg(windows)]
#[derive(Clone, Serialize)]
struct InstallStage {
    stage: &'static str,
}

/// The new app is now running: tell the helper waiting for it to finish.
pub(crate) fn report_launched() {
    #[cfg(target_os = "macos")]
    macos::report_launched();
}

#[cfg(windows)]
fn last_outcome() -> Option<UpdateOutcome> {
    let records = records_dir()?;
    let app = windows::installed_app().ok()?;
    let status = app.parent()?.join(windows::STATUS);
    outcome::take(&records, &status, cm_proto::VERSION)
}

#[cfg(not(windows))]
fn last_outcome() -> Option<UpdateOutcome> {
    None
}

#[cfg(target_os = "macos")]
type Prepared = macos::Prepared;
#[cfg(not(any(target_os = "macos", windows)))]
type Prepared = Unsupported;

#[cfg(target_os = "macos")]
fn prepare(file: &UpdateFile) -> Result<Prepared, Staging> {
    macos::prepare(file)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn prepare(_file: &UpdateFile) -> Result<Prepared, Staging> {
    Err(Staging::Other(failed("this system can't install updates")))
}

#[cfg(not(any(target_os = "macos", windows)))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", windows)))]
impl Unsupported {
    fn hand_over(self) -> Result<(), ApiError> {
        Err(failed("this system can't install updates"))
    }

    fn discard(self) {}
}

/// Where the installed app's update records go: next to the daemon's data, never inside
/// `updates/`, which holds only the download.
pub(crate) fn records_dir() -> Option<PathBuf> {
    cm_platform::Paths::from_env()
        .ok()
        .map(|paths| paths.data_dir().join("app-update"))
}

pub(crate) fn failed(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::UpdateFailed,
        format!("the update failed: {detail}"),
    )
    .with_param("detail", detail)
}

#[cfg(target_os = "macos")]
pub(crate) fn invalid(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::UpdateInvalid,
        format!("the update was refused: {detail}"),
    )
}
