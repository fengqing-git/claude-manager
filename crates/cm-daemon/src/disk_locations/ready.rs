//! Whether an account's Linux has a disk to start from, for what answers before Linux runs. A
//! conversation says that it started and takes its first message at once; when the disk turned
//! out to be elsewhere only then, that message would be lost with it.

use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, InstanceState};

use crate::daemon::Daemon;
use crate::disk_move;

/// A disk that is gone answers at once. One that sleeps takes longer, and is waited for by the
/// start itself.
const ANSWER_LIMIT: Duration = Duration::from_secs(3);

/// Refuses while the account's disk is on its way to another place, or can't be reached. An
/// account that runs has its disk.
pub(crate) async fn check_ready(daemon: &Daemon, id: InstanceId) -> Result<(), ApiError> {
    let state = daemon.instances.status(id).state;
    let is_moving = matches!(state, InstanceState::Moving { .. });
    if !is_moving && !matches!(state, InstanceState::Stopped | InstanceState::Failed { .. }) {
        return Ok(());
    }
    let instance = crate::resolve::instance(daemon, &id.to_string()).await?;
    if is_moving {
        return Err(disk_move::in_progress(instance.name.as_str()));
    }
    daemon
        .disk_locations
        .find_soon(&instance, ANSWER_LIMIT)
        .await
}
