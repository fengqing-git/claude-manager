//! The `team.*` methods: settings, tasks, and the agents on this computer.

use cm_model::InstanceId;
use cm_proto::{
    AddTeamImage, AgentCli, AgentOptions, AgentOptionsQuery, ApiError, CleanTeamJob,
    DeleteTeamJobs, DetectedHostAgent, Event, HostAgent, HostAgentTarget, InstanceTarget,
    NewHostAgent, ReplyToTeamJob, SetTeam, SteerTeamJob, TeamDeleted, TeamImageAdded, TeamJob,
    TeamJobReport, TeamJobTarget, TeamSettings, TeamSpeaker, TeamSteered, TeamTranscript,
    TeamTranscriptQuery, UpdateHostAgent,
};
use cm_proto::{AdoptTeamJob, TeamNotification, TeamNotified};
use cm_store::TeamSettingsRecord;

use super::jobs::Refusal;
use super::limits;
use crate::daemon::Daemon;
use crate::resolve;

/// More helpers than any computer has accounts.
const MAX_HELPERS: usize = 64;
const MAX_AGENTS: usize = 32;

pub(crate) async fn get(daemon: &Daemon, params: InstanceTarget) -> Result<TeamSettings, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let record = daemon
        .store
        .call(move |store| store.team_settings(id))
        .await?;
    Ok(view(record))
}

pub(crate) async fn set(daemon: &Daemon, params: SetTeam) -> Result<TeamSettings, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    // Turning an account's own 協作 on again would hand out new work the old way.
    if params.enabled && !daemon.team.allows_old_work() {
        let id = instance.id;
        let stored = daemon
            .store
            .call(move |store| store.team_settings(id))
            .await?;
        if !stored.enabled {
            return Err(ApiError::invalid_request(
                "tasks are now handed out in teams, on the Collaboration page",
            )
            .with_param("reason", "handed_out_in_team"));
        }
    }
    let helpers = checked_helpers(daemon, instance.id, params.helpers).await?;
    let agents = checked_agents(params.agents)?;
    let record = TeamSettingsRecord {
        instance: instance.id,
        enabled: params.enabled,
        helpers,
        agents,
        factory_running: true,
    };
    let saved = record.clone();
    daemon
        .store
        .call(move |store| store.set_team_settings(&saved))
        .await
        .map_err(|error| match error.code {
            // An account deleted meanwhile.
            cm_proto::ErrorCode::NotFound => ApiError::invalid_request(error.message),
            _ => error,
        })?;
    // The factory switch is not part of this setting: what is stored stays.
    let id = instance.id;
    let record = daemon
        .store
        .call(move |store| store.team_settings(id))
        .await
        .unwrap_or(record);
    let settings = view(record);
    tracing::info!(instance = %instance.id, enabled = settings.enabled, helpers = settings.helpers.len(), agents = settings.agents.len(), "changed who an account may hand tasks to");
    daemon.events.publish(Event::TeamChanged(settings.clone()));
    // Someone new may take waiting tasks now.
    daemon.team.kick();
    Ok(settings)
}

async fn checked_helpers(
    daemon: &Daemon,
    instance: InstanceId,
    helpers: Vec<InstanceId>,
) -> Result<Vec<InstanceId>, ApiError> {
    if helpers.len() > MAX_HELPERS {
        return Err(ApiError::invalid_request("too many accounts in helpers"));
    }
    let known: Vec<InstanceId> = daemon
        .store
        .call(|store| store.list_instances())
        .await?
        .into_iter()
        .map(|instance| instance.id)
        .collect();
    let mut checked = Vec::with_capacity(helpers.len());
    for helper in helpers {
        if helper == instance {
            return Err(
                ApiError::invalid_request("an account cannot hand tasks to itself")
                    .with_param("helper", helper),
            );
        }
        if !known.contains(&helper) {
            return Err(
                ApiError::invalid_request("helpers names an unknown account")
                    .with_param("helper", helper),
            );
        }
        if checked.contains(&helper) {
            return Err(ApiError::invalid_request("helpers names an account twice")
                .with_param("helper", helper));
        }
        checked.push(helper);
    }
    Ok(checked)
}

/// Agents must exist; the store refuses unknown ones.
fn checked_agents(agents: Vec<String>) -> Result<Vec<String>, ApiError> {
    if agents.len() > MAX_AGENTS {
        return Err(ApiError::invalid_request("too many agents in agents"));
    }
    let mut checked: Vec<String> = Vec::with_capacity(agents.len());
    for agent in agents {
        if checked.contains(&agent) {
            return Err(ApiError::invalid_request("agents names an agent twice")
                .with_param("agent", &agent));
        }
        checked.push(agent);
    }
    Ok(checked)
}

pub(crate) fn jobs(daemon: &Daemon) -> Vec<TeamJob> {
    daemon.team.jobs()
}

pub(crate) async fn pause(daemon: &Daemon, params: TeamJobTarget) -> Result<TeamJob, ApiError> {
    answer(&params.job, daemon.team.pause(&params.job).await)
}

pub(crate) async fn resume(daemon: &Daemon, params: TeamJobTarget) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon
            .team
            .resume_by(&params.job, None, TeamSpeaker::User)
            .await,
    )
}

pub(crate) async fn cancel(daemon: &Daemon, params: TeamJobTarget) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon.team.cancel(&params.job, TeamSpeaker::User).await,
    )
}

/// A follow-up from the app, checked like one from the main account's Claude Code.
pub(crate) async fn reply(daemon: &Daemon, params: ReplyToTeamJob) -> Result<TeamJob, ApiError> {
    limits::message(&params.message, "message").map_err(ApiError::invalid_request)?;
    let replied = daemon
        .team
        .reply_by(&params.job, params.message.clone(), TeamSpeaker::User)
        .await;
    if replied.is_ok() {
        daemon
            .team
            .tell_user_message(&params.job, &params.message, 0)
            .await;
    }
    answer(&params.job, replied)
}

pub(crate) async fn report(
    daemon: &Daemon,
    params: TeamJobTarget,
) -> Result<TeamJobReport, ApiError> {
    answer(&params.job, daemon.team.full_report(&params.job).await)
}

pub(crate) async fn clean(daemon: &Daemon, params: CleanTeamJob) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon
            .team
            .clean(&params.job, params.delete_branch, params.force)
            .await,
    )
}

pub(crate) async fn transcript(
    daemon: &Daemon,
    params: TeamTranscriptQuery,
) -> Result<TeamTranscript, ApiError> {
    let job = params.job.clone();
    answer(&job, daemon.team.transcript(params).await)
}

pub(crate) async fn add_image(
    daemon: &Daemon,
    params: AddTeamImage,
) -> Result<TeamImageAdded, ApiError> {
    daemon.team.add_image(params).await
}

pub(crate) async fn steer(daemon: &Daemon, params: SteerTeamJob) -> Result<TeamSteered, ApiError> {
    daemon.team.steer(params).await
}

pub(crate) async fn delete(
    daemon: &Daemon,
    params: DeleteTeamJobs,
) -> Result<TeamDeleted, ApiError> {
    daemon
        .team
        .delete(params)
        .await
        .map_err(ApiError::invalid_request)
}

/// The app names the conversation a task was handed out in.
pub(crate) async fn adopt(daemon: &Daemon, params: AdoptTeamJob) -> Result<TeamJob, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    answer(
        &params.job,
        daemon
            .team
            .adopt(&params.job, instance.id, &params.conversation)
            .await,
    )
}

pub(crate) async fn notifications(daemon: &Daemon) -> Vec<TeamNotification> {
    daemon.team.notifications().await
}

pub(crate) async fn notified(daemon: &Daemon, params: TeamNotified) {
    daemon.team.notified(params.ids).await;
}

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
    let added = daemon.team.add_agent(params).await;
    daemon.team.kick();
    added
}

pub(crate) async fn update_agent(
    daemon: &Daemon,
    params: UpdateHostAgent,
) -> Result<HostAgent, ApiError> {
    let updated = daemon.team.update_agent(params).await;
    daemon.team.kick();
    updated
}

pub(crate) async fn remove_agent(daemon: &Daemon, params: HostAgentTarget) -> Result<(), ApiError> {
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

pub(super) fn answer<T>(id: &str, done: Result<T, Refusal>) -> Result<T, ApiError> {
    done.map_err(|refusal| match refusal {
        Refusal::Unknown => ApiError::not_found("task", super::stream::clean(id, 40)),
        Refusal::NotNow(reason) => ApiError::invalid_request(reason).with_param("job", id),
        Refusal::Coded { text, reason } => ApiError::invalid_request(text)
            .with_param("job", id)
            .with_param("reason", reason),
    })
}

pub(super) fn view(record: TeamSettingsRecord) -> TeamSettings {
    TeamSettings {
        instance: record.instance,
        enabled: record.enabled,
        helpers: record.helpers,
        agents: record.agents,
        factory_running: record.factory_running,
    }
}
