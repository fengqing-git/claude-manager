//! What the main window hears about each account's desktop session (`desktop-status`).

use cm_model::InstanceId;
use cm_proto::{ApiError, BootPhase, DesktopInstallProgress};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Phase {
    Starting,
    Installing,
    Opening,
    Running,
    Closed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopStatus {
    pub(crate) instance: String,
    pub(crate) phase: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) boot_phase: Option<BootPhase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<ApiError>,
}

impl DesktopStatus {
    pub(crate) fn new(instance: InstanceId, phase: Phase) -> Self {
        Self {
            instance: instance.to_string(),
            phase,
            boot_phase: None,
            received: None,
            total: None,
            error: None,
        }
    }

    pub(crate) fn starting(instance: InstanceId, boot_phase: Option<BootPhase>) -> Self {
        Self {
            boot_phase,
            ..Self::new(instance, Phase::Starting)
        }
    }

    pub(crate) fn installing(instance: InstanceId, progress: DesktopInstallProgress) -> Self {
        Self {
            received: Some(progress.received),
            total: progress.total,
            ..Self::new(instance, Phase::Installing)
        }
    }

    pub(crate) fn failed(instance: InstanceId, error: ApiError) -> Self {
        Self {
            error: Some(error),
            ..Self::new(instance, Phase::Failed)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn leaves_out_what_a_phase_does_not_carry() {
        let instance = InstanceId::generate();
        assert_eq!(
            serde_json::to_value(DesktopStatus::new(instance, Phase::Running)).unwrap(),
            json!({"instance": instance.to_string(), "phase": "running"})
        );
        let starting = DesktopStatus::starting(instance, Some(BootPhase::StartingLinux));
        assert_eq!(
            serde_json::to_value(starting).unwrap(),
            json!({"instance": instance.to_string(), "phase": "starting", "bootPhase": "startingLinux"})
        );
        let installing = DesktopStatus::installing(
            instance,
            DesktopInstallProgress {
                received: 10,
                total: None,
            },
        );
        assert_eq!(
            serde_json::to_value(installing).unwrap(),
            json!({"instance": instance.to_string(), "phase": "installing", "received": 10})
        );
        let failed = DesktopStatus::failed(instance, ApiError::disconnected());
        assert_eq!(
            serde_json::to_value(failed).unwrap()["error"]["code"],
            "disconnected"
        );
    }
}
