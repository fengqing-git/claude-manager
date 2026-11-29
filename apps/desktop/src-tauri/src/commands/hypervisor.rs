//! Turning on Windows Hypervisor Platform, which Linux needs on Windows, and restarting
//! Windows to finish it. The interface calls these only after the person asks; Windows itself
//! asks before DISM gets administrator rights. Elsewhere both fail with `invalid_request`.

use std::sync::atomic::{AtomicBool, Ordering};

use cm_platform::EnableOutcome;
use cm_proto::{ApiError, ErrorCode};
use serde::Serialize;

use crate::error::ShellError;

/// Set while DISM runs, so that only one runs at a time.
static ENABLING: AtomicBool = AtomicBool::new(false);

/// How turning on Windows Hypervisor Platform ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(
    tag = "outcome",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum EnableResult {
    /// On and working, or already on.
    Enabled,
    /// On once Windows restarts.
    RestartRequired,
    /// The person declined the Windows administrator prompt.
    Cancelled,
    /// DISM failed with this exit code.
    Failed { exit_code: u32 },
}

impl From<EnableOutcome> for EnableResult {
    fn from(outcome: EnableOutcome) -> Self {
        match outcome {
            EnableOutcome::Enabled => Self::Enabled,
            EnableOutcome::RestartRequired => Self::RestartRequired,
            EnableOutcome::Cancelled => Self::Cancelled,
            EnableOutcome::Failed(exit_code) => Self::Failed { exit_code },
        }
    }
}

/// Holds [`ENABLING`] until dropped.
struct Enabling;

impl Enabling {
    fn begin() -> Option<Self> {
        ENABLING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Enabling {
    fn drop(&mut self) {
        ENABLING.store(false, Ordering::Release);
    }
}

/// Runs DISM to turn the feature on and waits for it, which can take minutes. Fails with
/// `busy` while an earlier request still runs.
#[tauri::command]
pub(crate) async fn enable_hypervisor_platform() -> Result<EnableResult, ApiError> {
    let Some(enabling) = Enabling::begin() else {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "Windows Hypervisor Platform is already being turned on",
        ));
    };
    // The guard lives as long as DISM, even if the page stops waiting.
    tokio::task::spawn_blocking(move || {
        let _enabling = enabling;
        enable()
    })
    .await
    .map_err(ShellError::from)?
}

/// Restarts Windows now; open apps can still ask to save first. Refused while the
/// hypervisor already works, as a restart would change nothing.
#[tauri::command]
pub(crate) async fn restart_windows() -> Result<(), ApiError> {
    tokio::task::spawn_blocking(restart)
        .await
        .map_err(ShellError::from)?
}

#[cfg(windows)]
fn enable() -> Result<EnableResult, ApiError> {
    if cm_platform::hypervisor_status().is_ready() {
        return Ok(EnableResult::Enabled);
    }
    let outcome =
        cm_platform::enable_hypervisor_platform().map_err(|source| ShellError::System {
            what: "run DISM to turn on Windows Hypervisor Platform",
            source,
        })?;
    tracing::info!(?outcome, "turning on Windows Hypervisor Platform ended");
    Ok(outcome.into())
}

#[cfg(windows)]
fn restart() -> Result<(), ApiError> {
    if cm_platform::hypervisor_status().is_ready() {
        return Err(ApiError::invalid_request(
            "Windows Hypervisor Platform already works, so no restart is needed",
        ));
    }
    tracing::info!("restarting Windows at the person's request");
    cm_platform::restart_windows().map_err(|source| {
        ShellError::System {
            what: "restart Windows",
            source,
        }
        .into()
    })
}

#[cfg(not(windows))]
fn enable() -> Result<EnableResult, ApiError> {
    Err(unsupported())
}

#[cfg(not(windows))]
fn restart() -> Result<(), ApiError> {
    Err(unsupported())
}

#[cfg(not(windows))]
fn unsupported() -> ApiError {
    ApiError::invalid_request("only Windows has Windows Hypervisor Platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_tagged_for_the_interface() {
        let json = |result: EnableResult| serde_json::to_value(result).unwrap();
        assert_eq!(
            json(EnableOutcome::Enabled.into()),
            serde_json::json!({ "outcome": "enabled" })
        );
        assert_eq!(
            json(EnableOutcome::RestartRequired.into()),
            serde_json::json!({ "outcome": "restart_required" })
        );
        assert_eq!(
            json(EnableOutcome::Cancelled.into()),
            serde_json::json!({ "outcome": "cancelled" })
        );
        assert_eq!(
            json(EnableOutcome::Failed(87).into()),
            serde_json::json!({ "outcome": "failed", "exitCode": 87 })
        );
    }

    #[test]
    fn only_one_request_runs_at_a_time() {
        let first = Enabling::begin().unwrap();
        assert!(Enabling::begin().is_none());
        drop(first);
        assert!(Enabling::begin().is_some());
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_refuse_both() {
        assert_eq!(enable().unwrap_err().code, ErrorCode::InvalidRequest);
        assert_eq!(restart().unwrap_err().code, ErrorCode::InvalidRequest);
    }
}
