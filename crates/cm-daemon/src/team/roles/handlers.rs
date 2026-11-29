//! The methods of part B of `docs/role-teams.md`: tasks for roles from the app, the members'
//! states, holding a member, the activity feed, handoff packs and related tasks.

use cm_proto::{
    ApiError, CreateTeamRoleTasks, HoldTeamWorker, TeamActivityPage, TeamActivityQuery,
    TeamHandoffView, TeamJob, TeamJobTarget, TeamRelated, TeamSpeaker, TeamWorkerView,
};

use super::create::Dispatch;
use crate::daemon::Daemon;

fn unknown_task(job: &str) -> ApiError {
    ApiError::not_found("task", crate::team::stream::clean(job, 40))
}

fn unknown_team(team: &str) -> ApiError {
    ApiError::not_found("team", crate::team::stream::clean(team, 40))
}

pub(crate) async fn create_tasks(
    daemon: &Daemon,
    params: CreateTeamRoleTasks,
) -> Result<Vec<TeamJob>, ApiError> {
    if !cm_proto::is_team_id(&params.team) || daemon.team.role_team(&params.team).await.is_none() {
        return Err(unknown_team(&params.team));
    }
    // A goal's tasks report to its main conversation.
    let conversation = match &params.goal {
        Some(goal) => {
            let (team, id) = (params.team.clone(), goal.clone());
            let found = daemon
                .store
                .call(move |store| store.team_goal(&id))
                .await?
                .filter(|goal| goal.team == team)
                .ok_or_else(|| ApiError::not_found("goal", crate::team::stream::clean(goal, 40)))?;
            found.session
        }
        None => None,
    };
    daemon
        .team
        .create_role_tasks(
            Dispatch {
                team: params.team,
                goal: params.goal,
                conversation,
                lead: None,
                by: TeamSpeaker::User,
                spawned: None,
            },
            &params.folder,
            params.tasks,
        )
        .await
        .map_err(ApiError::invalid_request)
}

pub(crate) async fn workers(daemon: &Daemon) -> Result<Vec<TeamWorkerView>, ApiError> {
    Ok(daemon.team.worker_views().await)
}

pub(crate) async fn hold_worker(
    daemon: &Daemon,
    params: HoldTeamWorker,
) -> Result<TeamWorkerView, ApiError> {
    daemon
        .team
        .hold_worker(&params.worker, params.is_held)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("member", params.worker.key()))
}

pub(crate) async fn activity(
    daemon: &Daemon,
    params: TeamActivityQuery,
) -> Result<TeamActivityPage, ApiError> {
    if !cm_proto::is_team_id(&params.team) || daemon.team.role_team(&params.team).await.is_none() {
        return Err(unknown_team(&params.team));
    }
    daemon.team.activity_page(&params).await
}

pub(crate) async fn handoff(
    daemon: &Daemon,
    params: TeamJobTarget,
) -> Result<TeamHandoffView, ApiError> {
    let next = daemon.team.next_member(&params.job).await;
    daemon
        .team
        .handoff_view(&params.job, next)
        .await
        .ok_or_else(|| unknown_task(&params.job))
}

pub(crate) async fn related(
    daemon: &Daemon,
    params: TeamJobTarget,
) -> Result<TeamRelated, ApiError> {
    daemon
        .team
        .related(&params.job)
        .ok_or_else(|| unknown_task(&params.job))
}
