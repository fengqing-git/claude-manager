//! An account's network traffic, sent once a second while it runs (`instance.traffic`).

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// What a running account exchanged with the outside world through its gateway. Up is from the
/// account to the outside world, down the reverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TrafficSample {
    pub instance: InstanceId,
    /// Bytes per second sent over the last second.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub up: u64,
    /// Bytes per second received over the last second.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub down: u64,
    /// Bytes sent since the account started.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub sent: u64,
    /// Bytes received since the account started.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub received: u64,
}
