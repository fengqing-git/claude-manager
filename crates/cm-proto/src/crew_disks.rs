//! Free space of the disks a project's work lands on (`docs/crew.md`〈磁碟空間〉).

use serde::{Deserialize, Serialize};

/// Most disks told of this computer, and of each machine a status command reports.
pub const MAX_CREW_DISKS: usize = 16;

/// One disk: a volume of this computer, or one a status command reports (untrusted, bounded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewDisk {
    pub name: String,
    /// Where this computer mounts it; none for another machine's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub path: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub free_bytes: u64,
    /// Unknown when the system or the command does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub total_bytes: Option<u64>,
    /// It holds one of the project's folders.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_project: bool,
    /// Another computer's, mounted here over the network.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_network: bool,
    /// Nearly full: under 20 GB free, and under a tenth of its size when that is known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_low: bool,
}
