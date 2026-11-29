mod disk_usage;
mod reset;

use cm_proto::{ApiError, Check, ErrorCode, ShutdownParams, Snapshot, SystemStatus};

pub(crate) use self::disk_usage::disk_usage;
pub(crate) use self::reset::reset;
use crate::daemon::Daemon;
use crate::{doctor, views};

pub(crate) fn status(daemon: &Daemon) -> SystemStatus {
    views::system_status(daemon)
}

pub(crate) async fn snapshot(daemon: &Daemon) -> Result<Snapshot, ApiError> {
    views::snapshot(daemon, None).await
}

pub(crate) async fn doctor(daemon: &Daemon) -> Result<Vec<Check>, ApiError> {
    doctor::run(daemon).await
}

/// Refuses with `busy` while accounts run, unless forced. The caller begins the shutdown after
/// the answer has been sent.
pub(crate) fn check_shutdown(daemon: &Daemon, params: &ShutdownParams) -> Result<(), ApiError> {
    if !params.force && daemon.is_busy() {
        return Err(ApiError::new(
            ErrorCode::Busy,
            "accounts are running; stop them first or force the shutdown",
        ));
    }
    Ok(())
}
