//! Downloadable parts accounts need: the Linux base image.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ComponentId {
    /// The Debian base image every account's disk starts from.
    Linux,
}

impl ComponentId {
    pub const ALL: [ComponentId; 1] = [Self::Linux];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
        }
    }
}

/// Parameters of `components.install`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstallComponent {
    pub id: ComponentId,
}

/// Names one component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ComponentTarget {
    pub id: ComponentId,
}

/// A component as installed now, and what is happening to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ComponentInfo {
    pub id: ComponentId,
    pub state: ComponentState,
    /// The installed version; kept while a newer one downloads or after an update failed.
    pub version: Option<String>,
    /// Space the installed version takes up on disk.
    pub size_mib: Option<u32>,
}

impl ComponentInfo {
    /// A component with nothing but its state and version.
    pub fn new(id: ComponentId, state: ComponentState) -> Self {
        Self {
            id,
            state,
            version: None,
            size_mib: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ComponentState {
    NotInstalled,
    /// Finding out which version is the newest.
    Resolving,
    Downloading {
        percent: Option<u8>,
        received_mib: u32,
        total_mib: Option<u32>,
    },
    /// Unpacking the download and checking it.
    Extracting {
        percent: Option<u8>,
    },
    Installed,
    /// The last install failed; `version` tells whether an older one is still installed.
    Failed {
        error: ApiError,
    },
}

impl ComponentState {
    /// Whether an install is under way.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Resolving | Self::Downloading { .. } | Self::Extracting { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn components_have_the_documented_shapes() {
        let info = ComponentInfo::new(
            ComponentId::Linux,
            ComponentState::Downloading {
                percent: Some(42),
                received_mib: 120,
                total_mib: Some(290),
            },
        );
        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({
                "id": "linux",
                "state": {"kind": "downloading", "percent": 42, "receivedMib": 120, "totalMib": 290},
                "version": null,
                "sizeMib": null,
            })
        );
        assert!(info.state.is_busy());
        assert!(!ComponentState::Installed.is_busy());
        let target: ComponentTarget = serde_json::from_value(json!({"id": "linux"})).unwrap();
        assert_eq!(target.id, ComponentId::Linux);
    }

    #[test]
    fn installs_name_the_component_only() {
        let install: InstallComponent = serde_json::from_value(json!({"id": "linux"})).unwrap();
        assert_eq!(install.id, ComponentId::Linux);
        assert!(serde_json::from_value::<InstallComponent>(json!({"id": "unknown"})).is_err());
    }
}
