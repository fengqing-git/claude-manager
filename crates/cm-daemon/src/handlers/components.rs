//! `components.*`: the Linux base image.

use cm_proto::{
    ApiError, BootPhase, ComponentId, ComponentInfo, ComponentTarget, InstallComponent,
    InstanceState,
};

use crate::daemon::Daemon;

/// Every component, with what is installed.
pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<ComponentInfo>, ApiError> {
    Ok(daemon.components.list())
}

/// The components as last seen, without looking at the disk again (for snapshots).
pub(crate) fn current(daemon: &Daemon) -> Vec<ComponentInfo> {
    daemon.components.list()
}

pub(crate) async fn install(
    daemon: &Daemon,
    params: InstallComponent,
) -> Result<ComponentInfo, ApiError> {
    match params.id {
        ComponentId::Linux => Ok(daemon.components.install()),
    }
}

pub(crate) async fn cancel(
    daemon: &Daemon,
    params: ComponentTarget,
) -> Result<ComponentInfo, ApiError> {
    match params.id {
        ComponentId::Linux => Ok(daemon.components.cancel().await),
    }
}

/// Refused while an account waits for the image or copies its disk from it.
pub(crate) async fn remove(
    daemon: &Daemon,
    params: ComponentTarget,
) -> Result<ComponentInfo, ApiError> {
    match params.id {
        ComponentId::Linux => {
            let is_in_use = daemon.instances.all().iter().any(|handle| {
                matches!(
                    handle.status().state,
                    InstanceState::Starting {
                        phase: BootPhase::WaitingForDownload | BootPhase::PreparingDisk
                    }
                )
            });
            daemon.components.remove(is_in_use).await
        }
    }
}
