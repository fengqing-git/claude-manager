//! Ports a plugin sets: service ports listen on this computer's own address only.

use cm_plugin_channel::ApiError;
use cm_proto::method::{PortAdd, PortUpdate};
use serde_json::Value;

use super::{Call, refused};

/// The only address plugins' service ports listen on.
pub(super) const LOOPBACK: &str = "127.0.0.1";
/// Ports below it are the system's.
pub(super) const FIRST_PORT: u16 = 1024;

fn system_port(field: &str) -> ApiError {
    refused(
        "system_port",
        Some(field),
        format!("plugins use ports from {FIRST_PORT} on"),
    )
}

fn listen_here(bind_address: &str, host_port: u16) -> Result<(), ApiError> {
    if bind_address != LOOPBACK {
        return Err(refused(
            "loopback_only",
            Some("bindAddress"),
            format!("plugins' service ports listen on {LOOPBACK} only"),
        ));
    }
    if host_port < FIRST_PORT {
        return Err(system_port("hostPort"));
    }
    Ok(())
}

pub(super) async fn add_port(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let rule = super::params::<PortAdd>(&params)?;
    listen_here(&rule.bind_address, rule.host_port)?;
    call.daemon(params).await
}

pub(super) async fn update_port(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let rule = super::params::<PortUpdate>(&params)?;
    listen_here(&rule.bind_address, rule.host_port)?;
    call.daemon(params).await
}
