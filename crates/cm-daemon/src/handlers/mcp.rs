//! `mcp.*`: this computer's MCP servers offered to the accounts, and `host.*`: the accounts'
//! control of this computer through Claude Manager's own `host` server.

use cm_proto::{
    ApiError, HostControlStatus, McpServer, McpServerTarget, McpServers, NewMcpServer,
    SetMcpEnabled,
};

use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn list(daemon: &Daemon) -> Result<McpServers, ApiError> {
    daemon.mcp.list().await
}

pub(crate) async fn set_enabled(
    daemon: &Daemon,
    params: SetMcpEnabled,
) -> Result<McpServer, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    daemon
        .mcp
        .set_enabled(&params.server, instance.id, params.enabled)
        .await
}

pub(crate) async fn add(daemon: &Daemon, params: NewMcpServer) -> Result<McpServer, ApiError> {
    daemon.mcp.add(params).await
}

pub(crate) async fn remove(daemon: &Daemon, params: McpServerTarget) -> Result<(), ApiError> {
    daemon.mcp.remove(&params.server).await
}

pub(crate) async fn host_status(daemon: &Daemon) -> Result<HostControlStatus, ApiError> {
    Ok(daemon.mcp.host_status().await)
}

pub(crate) fn host_stop(daemon: &Daemon) -> Result<(), ApiError> {
    daemon.mcp.host_stop();
    Ok(())
}
