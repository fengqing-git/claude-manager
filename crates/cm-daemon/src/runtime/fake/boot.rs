use std::time::Duration;

use cm_model::Instance;
use cm_proto::{ApiError, BootPhase, ErrorCode};
use tokio_util::sync::CancellationToken;

use crate::runtime::ProgressFn;

pub(super) async fn run(
    instance: &Instance,
    is_first_boot: bool,
    step: Duration,
    progress: &ProgressFn,
    cancel: &CancellationToken,
) -> Result<(), ApiError> {
    // The real runtime's order; the actor reports `ready` after these.
    let mut phases = vec![
        BootPhase::CheckingProxy,
        BootPhase::PreparingDisk,
        BootPhase::StartingLinux,
        BootPhase::WaitingForLinux,
    ];
    if is_first_boot {
        phases.push(BootPhase::FirstTimeSetup);
    }
    phases.push(BootPhase::ConnectingFolders);
    for phase in phases {
        progress(phase, None);
        match phase {
            BootPhase::CheckingProxy if instance.proxy_id.is_none() => {
                return Err(
                    ApiError::new(ErrorCode::ProxyNotSet, "the account has no proxy")
                        .with_param("account", instance.slot.command()),
                );
            }
            BootPhase::FirstTimeSetup => {
                for percent in [0, 50, 100] {
                    progress(phase, Some(percent));
                    pause(step / 3, cancel).await?;
                }
            }
            _ => pause(step, cancel).await?,
        }
    }
    Ok(())
}

async fn pause(duration: Duration, cancel: &CancellationToken) -> Result<(), ApiError> {
    tokio::select! {
        () = tokio::time::sleep(duration) => Ok(()),
        () = cancel.cancelled() => Err(ApiError::new(ErrorCode::Cancelled, "the start was cancelled")),
    }
}
