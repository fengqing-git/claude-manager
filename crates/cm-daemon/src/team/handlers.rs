//! The agents on this computer: `team.agents` and what changes them.

use cm_proto::{
    AgentCli, AgentOptions, AgentOptionsQuery, ApiError, DetectedHostAgent, HostAgent,
    HostAgentTarget, NewHostAgent, TeamMemberRef, UpdateHostAgent,
};

use crate::daemon::Daemon;

pub(crate) async fn agents(daemon: &Daemon) -> Result<Vec<HostAgent>, ApiError> {
    daemon.team.agents().await
}

pub(crate) async fn detect_agents(daemon: &Daemon) -> Vec<DetectedHostAgent> {
    daemon.team.detect_agents().await
}

pub(crate) fn agent_catalog() -> Vec<AgentCli> {
    super::agents::catalog::views()
}

pub(crate) async fn add_agent(
    daemon: &Daemon,
    params: NewHostAgent,
) -> Result<HostAgent, ApiError> {
    daemon.team.add_agent(params).await
}

pub(crate) async fn update_agent(
    daemon: &Daemon,
    params: UpdateHostAgent,
) -> Result<HostAgent, ApiError> {
    daemon.team.update_agent(params).await
}

pub(crate) async fn remove_agent(daemon: &Daemon, params: HostAgentTarget) -> Result<(), ApiError> {
    let worker = TeamMemberRef::Agent(params.agent.clone());
    let workers = daemon.crew.workers().await?;
    if workers
        .iter()
        .any(|each| each.worker == worker && !each.running.is_empty())
    {
        return Err(
            ApiError::invalid_request("the agent works on a task; stop it first")
                .with_param("reason", "working")
                .with_param("agent", &params.agent),
        );
    }
    daemon.team.remove_agent(&params.agent).await
}

pub(crate) async fn agent_options(
    daemon: &Daemon,
    params: AgentOptionsQuery,
) -> Result<AgentOptions, ApiError> {
    daemon.team.agent_options(params).await
}

pub(crate) async fn check_agent(
    daemon: &Daemon,
    params: HostAgentTarget,
) -> Result<HostAgent, ApiError> {
    daemon.team.check_agent(&params.agent).await
}
