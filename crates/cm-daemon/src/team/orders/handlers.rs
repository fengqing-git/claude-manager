//! The work-order methods (`team.create`, `team.update`, `team.move`, `team.accept`,
//! `team.sendBack`, `team.retry`, `team.reassign`, `team.history`, `team.setFactory`,
//! `team.watching`, `team.acceptances`, `team.rests`, `team.endRest`, `team.quota`).

use cm_proto::{
    AcceptTeamTask, ApiError, CreateTeamTasks, Event, MoveTeamTask, ReassignTeamTask,
    SendBackTeamTask, SetTeamFactory, TeamAcceptance, TeamJob, TeamJobHistory, TeamJobTarget,
    TeamSettings, TeamSpeaker, TeamWatching, UpdateTeamTask,
};

use super::super::handlers::{answer, view};
use super::super::jobs::Refusal;
use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn create(
    daemon: &Daemon,
    params: CreateTeamTasks,
) -> Result<Vec<TeamJob>, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    // Once the account's 協作 became a team, its tasks are made there (`teams.createTasks`).
    daemon
        .team
        .refuses_old_tasks(instance.id)
        .await
        .map_err(|refusal| {
            ApiError::invalid_request(refusal).with_param("reason", "handed_out_in_team")
        })?;
    daemon
        .team
        .create_tasks(instance.id, &params.folder, params.tasks, TeamSpeaker::User)
        .await
        .map_err(ApiError::invalid_request)
}

pub(crate) async fn update(daemon: &Daemon, params: UpdateTeamTask) -> Result<TeamJob, ApiError> {
    let job = params.job.clone();
    answer(&job, daemon.team.update_task(params).await)
}

pub(crate) async fn move_task(daemon: &Daemon, params: MoveTeamTask) -> Result<TeamJob, ApiError> {
    let job = params.job.clone();
    answer(&job, daemon.team.move_task(params).await)
}

pub(crate) async fn accept(daemon: &Daemon, params: AcceptTeamTask) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon
            .team
            .accept(&params.job, params.note, TeamSpeaker::User)
            .await,
    )
}

pub(crate) async fn send_back(
    daemon: &Daemon,
    params: SendBackTeamTask,
) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon
            .team
            .send_back(&params.job, params.feedback, TeamSpeaker::User)
            .await,
    )
}

pub(crate) async fn retry(daemon: &Daemon, params: TeamJobTarget) -> Result<TeamJob, ApiError> {
    answer(&params.job, daemon.team.retry(&params.job).await)
}

pub(crate) async fn reassign(
    daemon: &Daemon,
    params: ReassignTeamTask,
) -> Result<TeamJob, ApiError> {
    answer(
        &params.job,
        daemon
            .team
            .reassign_to(
                &params.job,
                params.eligibility,
                params.to,
                TeamSpeaker::User,
            )
            .await,
    )
}

pub(crate) async fn history(
    daemon: &Daemon,
    params: TeamJobTarget,
) -> Result<TeamJobHistory, ApiError> {
    let found = daemon.team.history(&params.job).await;
    answer(&params.job, found.ok_or(Refusal::Unknown))
}

pub(crate) async fn set_factory(
    daemon: &Daemon,
    params: SetTeamFactory,
) -> Result<TeamSettings, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let (id, running) = (instance.id, params.running);
    let record = daemon
        .store
        .call(move |store| {
            store.set_team_factory(id, running)?;
            store.team_settings(id)
        })
        .await?;
    let settings = view(record);
    tracing::info!(instance = %id, running, "switched an account's factory");
    daemon.events.publish(Event::TeamChanged(settings.clone()));
    daemon.team.factory_switched(id, running);
    Ok(settings)
}

pub(crate) fn watching(daemon: &Daemon, params: TeamWatching) -> Result<(), ApiError> {
    daemon
        .team
        .watch(params.viewer, params.conversations)
        .map_err(ApiError::invalid_request)
}

pub(crate) fn acceptances(daemon: &Daemon) -> Vec<TeamAcceptance> {
    daemon.team.acceptances()
}

pub(crate) async fn rests(daemon: &Daemon) -> Vec<cm_proto::TeamWorkerRest> {
    daemon.team.worker_rests().await
}

pub(crate) async fn end_rest(
    daemon: &Daemon,
    params: cm_proto::EndTeamRest,
) -> Result<Vec<cm_proto::TeamWorkerRest>, ApiError> {
    daemon.team.end_rest_asked(params).await
}

pub(crate) async fn quota(daemon: &Daemon) -> Vec<cm_proto::TeamAccountQuota> {
    daemon.team.account_quotas().await
}
