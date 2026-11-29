//! Saved, explicit host TCP listeners for one account's Linux services.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PortInterface {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PortForwardState {
    Disabled,
    Stopped,
    Listening,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PortForward {
    pub id: String,
    pub instance_id: InstanceId,
    pub account_name: String,
    pub account_command: String,
    pub bind_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub enabled: bool,
    pub state: PortForwardState,
    /// A stable reason: address_unavailable, port_in_use, bind_failed or service_unavailable.
    pub error: Option<String>,
}

fn loopback() -> String {
    "127.0.0.1".into()
}
fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewPortForward {
    pub instance: String,
    #[serde(default = "loopback")]
    pub bind_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    #[serde(default = "enabled")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdatePortForward {
    pub id: String,
    pub bind_address: String,
    pub host_port: u16,
    pub guest_port: u16,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortForwardTarget {
    pub id: String,
}
