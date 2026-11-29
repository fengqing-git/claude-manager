//! Claude Manager on macOS starts only from an Applications folder. Opened anywhere else, such as
//! straight from Downloads (where macOS runs a read-only translocated copy) or from a disk image,
//! it starts no background service and registers nothing; its window only offers to move it.
//! Development builds, self-tests and runs with a data folder of their own start anywhere.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use cm_proto::ApiError;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::AppLocation;

/// Where this launch was refused to start from, or nothing when it may start.
pub(crate) struct LaunchGate(Option<AppLocation>);

impl LaunchGate {
    pub(crate) fn decide(is_standalone: bool) -> Self {
        Self(if is_standalone { None } else { blocked() })
    }

    pub(crate) fn is_blocked(&self) -> bool {
        self.0.is_some()
    }

    /// Refuses whatever would reach, start or replace a background service: a refused launch
    /// starts none.
    pub(crate) fn refuse_if_blocked(&self) -> Result<(), ApiError> {
        if self.is_blocked() {
            return Err(ApiError::invalid_request(
                "Claude Manager was opened outside the Applications folder and starts no background service",
            ));
        }
        Ok(())
    }
}

/// The background service a refused launch finds running, for the window to say what moving
/// stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum GateService {
    None,
    /// `accounts` is `None` for a service of another version, whose accounts can't be counted.
    Running {
        accounts: Option<usize>,
    },
    /// It holds the data folder but doesn't answer: moving is refused.
    Unreachable,
}

/// The place this launch refused to start from, for the window to say so; `None` when the app
/// started normally.
#[tauri::command]
pub(crate) fn app_launch_blocked(gate: State<'_, LaunchGate>) -> Option<AppLocation> {
    gate.0.clone()
}

/// What moving would have to stop first. Only for a refused launch.
#[tauri::command]
pub(crate) async fn app_launch_blocked_service(
    gate: State<'_, LaunchGate>,
) -> Result<GateService, ApiError> {
    if !gate.is_blocked() {
        return Err(ApiError::invalid_request("this launch was not refused"));
    }
    service().await
}

/// Another launch of this app handed over to this one. A refused launch quits for a copy that
/// may start (one in an Applications folder, which then opens again by itself); `false` leaves
/// the handover to the caller.
pub(crate) fn hand_over_to_launch(app: &AppHandle, args: &[String], cwd: &str) -> bool {
    if !app.state::<LaunchGate>().is_blocked() {
        return false;
    }
    let Some(bundle) = launch_to_open(args, cwd) else {
        return false;
    };
    quit_for(app, &bundle)
}

/// The app was opened again while refused: after Finder moved this very app into an
/// Applications folder, it quits and opens from there.
pub(crate) fn reopened(app: &AppHandle) -> bool {
    if !app.state::<LaunchGate>().is_blocked() {
        return false;
    }
    let Some(bundle) = moved_into_applications() else {
        return false;
    };
    quit_for(app, &bundle)
}

#[cfg(target_os = "macos")]
fn quit_for(app: &AppHandle, bundle: &std::path::Path) -> bool {
    tracing::info!(path = %bundle.display(), "a copy in an Applications folder was opened; quitting for it");
    match super::relocate::open_after_quit(bundle) {
        Ok(()) => {
            app.exit(0);
            true
        }
        Err(error) => {
            tracing::warn!(error = %error.message, "could not hand over to the copy in Applications");
            false
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn quit_for(_app: &AppHandle, _bundle: &std::path::Path) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn blocked() -> Option<AppLocation> {
    if cfg!(debug_assertions) {
        return None;
    }
    let location = super::location::Location::current()?;
    let home = cm_platform::user_home_dir().ok();
    if location.is_settled(home.as_deref()) {
        return None;
    }
    tracing::warn!(
        path = %location.bundle.display(),
        translocated = location.is_translocated,
        "opened outside the Applications folder; nothing starts until it is moved there"
    );
    let plan = super::relocate::plan_refused(
        &location,
        std::path::Path::new(super::location::APPLICATIONS),
        home.as_deref(),
    );
    Some(location.view(&plan))
}

#[cfg(not(target_os = "macos"))]
fn blocked() -> Option<AppLocation> {
    None
}

#[cfg(target_os = "macos")]
async fn service() -> Result<GateService, ApiError> {
    Ok(super::gate_service::find().await?.view())
}

#[cfg(not(target_os = "macos"))]
async fn service() -> Result<GateService, ApiError> {
    Ok(GateService::None)
}

/// The bundle of another launch's program (`args[0]`, against `cwd` when relative) when it is
/// this app in an Applications folder, where it may start.
#[cfg(target_os = "macos")]
fn launch_to_open(args: &[String], cwd: &str) -> Option<std::path::PathBuf> {
    let home = cm_platform::user_home_dir().ok();
    let ours = super::location::Location::current()?;
    launch_in_applications(
        args,
        std::path::Path::new(cwd),
        home.as_deref(),
        &ours.running,
    )
}

#[cfg(not(target_os = "macos"))]
fn launch_to_open(_args: &[String], _cwd: &str) -> Option<std::path::PathBuf> {
    None
}

#[cfg(target_os = "macos")]
pub(super) fn launch_in_applications(
    args: &[String],
    cwd: &std::path::Path,
    home: Option<&std::path::Path>,
    ours: &std::path::Path,
) -> Option<std::path::PathBuf> {
    use super::location::{bundle_of, in_applications};
    use super::macos::plist_value;
    use super::translocation::{Translocation, translocation};

    let program = cwd.join(args.first()?);
    let bundle = bundle_of(&program)?;
    let identifier = |bundle: &std::path::Path| plist_value(bundle, "CFBundleIdentifier").ok();
    let is_ours = identifier(&bundle).is_some() && identifier(&bundle) == identifier(ours);
    (is_ours
        && bundle != ours
        && in_applications(&bundle, home)
        && translocation(&bundle) == Translocation::None)
        .then_some(bundle)
}

/// This app's bundle where it is now, when Finder moved it into an Applications folder since
/// it started.
#[cfg(target_os = "macos")]
fn moved_into_applications() -> Option<std::path::PathBuf> {
    let started = super::location::Location::current()?;
    let now = super::location::bundle_of(&program_now()?)?;
    let home = cm_platform::user_home_dir().ok();
    (now != started.running && super::location::in_applications(&now, home.as_deref()))
        .then_some(now)
}

#[cfg(not(target_os = "macos"))]
fn moved_into_applications() -> Option<std::path::PathBuf> {
    None
}

/// The program file of this process as the kernel finds it now; unlike `current_exe`, it
/// follows a move of the running app.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn program_now() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn proc_pidpath(pid: i32, buffer: *mut u8, size: u32) -> i32;
    }
    // PROC_PIDPATHINFO_MAXSIZE
    let mut buffer = vec![0_u8; 4 * 1024];
    let pid = i32::try_from(std::process::id()).ok()?;
    let size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is live and writable for `size` bytes; the call writes at most that many.
    let written = unsafe { proc_pidpath(pid, buffer.as_mut_ptr(), size) };
    let written = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)?;
    Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(
        buffer.get(..written)?,
    )))
}

/// Puts a refused app into an Applications folder and opens it from there, or opens the copy
/// already there. Nothing of this launch runs, but a background service of the copy a move
/// replaces may: it stops first (the window asked about its accounts). Returns only on failure.
#[cfg(target_os = "macos")]
pub(super) async fn settle(app: &AppHandle) -> Result<(), ApiError> {
    use super::relocate::Settle;

    tracing::info!("moving the app to the Applications folder before it starts");
    let settled = tauri::async_runtime::spawn_blocking(super::relocate::settle_refused)
        .await
        .map_err(|error| super::failed(&format!("the move stopped: {error}")))??;
    match settled {
        Settle::Open(bundle) => super::relocate::open_after_quit(&bundle)?,
        Settle::Move(mut prepared) => {
            let stopped = match super::gate_service::find().await {
                Ok(found) => found.stop().await,
                Err(error) => Err(error),
            };
            match stopped {
                Ok(daemon) => prepared.daemon = daemon,
                Err(error) => {
                    prepared.discard();
                    return Err(error);
                }
            }
            prepared.hand_over()?;
        }
    }
    app.exit(0);
    Ok(())
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
