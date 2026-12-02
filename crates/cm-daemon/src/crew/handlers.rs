//! The `crew.*` methods.

use std::sync::Arc;

use cm_proto::{
    AddCrewMember, AddTeamImage, AnswerCrewTask, ApiError, ApplyCrewLineup, CloseCrewTask,
    CrewGoal, CrewGoalTarget, CrewHandbook, CrewLineup, CrewLineupQuery, CrewLineupTarget,
    CrewMemberTarget, CrewMerge, CrewOldWorktrees, CrewProject, CrewProjectTarget, CrewSent,
    CrewSpeaker, CrewTask, CrewTaskDetail, CrewTaskPage, CrewTaskTarget, CrewTasksQuery,
    CrewWorker, EndTeamRest, FolderView, GiveCrewFolder, HoldCrewMember, HostUsage, MergeCrewTasks,
    MoveCrewMember, MoveCrewTask, NewCrewProject, SendCrewGoal, SendCrewTask, SetCrewHandbook,
    SetCrewMemberImage, StartCrewGoal, TeamActor, TeamImageAdded, TeamRoleImage, TeamTranscript,
    TeamTranscriptQuery, TeamsPauseState, UpdateCrewGoal, UpdateCrewMember, UpdateCrewProject,
};

use super::actions::By;
use crate::daemon::Daemon;

/// Most tasks merged in one call.
const MAX_MERGES: usize = 50;

/// Git that stopping the daemon waits for.
async fn finish<T: Send + 'static>(
    daemon: &Arc<Daemon>,
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    daemon.crew.finish(work).await.unwrap_or_else(|| {
        Err(ApiError::internal(
            "it failed inside Claude Manager; look how the task stands before trying again",
        ))
    })
}

/// This computer's usage, with the crew's agents and what waits for memory.
pub(crate) async fn host_usage(daemon: &Arc<Daemon>) -> Result<HostUsage, ApiError> {
    let usage = daemon.team.host_usage().await?;
    let (agents, waiting) = daemon.crew.host_load();
    Ok(HostUsage {
        agents_running: usage.agents_running.saturating_add(agents),
        tasks_waiting_for_memory: usage.tasks_waiting_for_memory.saturating_add(waiting),
        ..usage
    })
}

/// The crew, unless what the store keeps of it could not be read.
fn crew(daemon: &Arc<Daemon>) -> Result<&Arc<super::Crew>, ApiError> {
    daemon.crew.check()?;
    Ok(&daemon.crew)
}

pub(crate) async fn projects(daemon: &Arc<Daemon>) -> Result<Vec<CrewProject>, ApiError> {
    Ok(crew(daemon)?.projects())
}

pub(crate) async fn create_project(
    daemon: &Arc<Daemon>,
    params: NewCrewProject,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.create_project(params).await
}

pub(crate) async fn update_project(
    daemon: &Arc<Daemon>,
    params: UpdateCrewProject,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.update_project(params).await
}

pub(crate) async fn delete_project(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<(), ApiError> {
    crew(daemon)?.delete_project(&params.project).await
}

pub(crate) async fn add_member(
    daemon: &Arc<Daemon>,
    params: AddCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.add_member(params).await
}

pub(crate) async fn update_member(
    daemon: &Arc<Daemon>,
    params: UpdateCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.update_member(params).await
}

pub(crate) async fn remove_member(
    daemon: &Arc<Daemon>,
    params: CrewMemberTarget,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.remove_member(params).await
}

pub(crate) async fn move_member(
    daemon: &Arc<Daemon>,
    params: MoveCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.move_member(params).await
}

pub(crate) async fn hold_member(
    daemon: &Arc<Daemon>,
    params: HoldCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.hold_member(params).await
}

pub(crate) async fn set_member_image(
    daemon: &Arc<Daemon>,
    params: SetCrewMemberImage,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.set_member_image(params).await
}

pub(crate) async fn member_image(
    daemon: &Arc<Daemon>,
    params: CrewMemberTarget,
) -> Result<Option<TeamRoleImage>, ApiError> {
    crew(daemon)?.member_image(params).await
}

pub(crate) async fn handbook(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewHandbook, ApiError> {
    crew(daemon)?.handbook(&params.project)
}

pub(crate) async fn set_handbook(
    daemon: &Arc<Daemon>,
    params: SetCrewHandbook,
) -> Result<CrewHandbook, ApiError> {
    crew(daemon)?
        .set_handbook(&params.project, &params.text, TeamActor::User)
        .await
}

/// The person lets a member's account use a shared folder that holds one of the project's.
pub(crate) async fn give_folder(
    daemon: &Arc<Daemon>,
    params: GiveCrewFolder,
) -> Result<FolderView, ApiError> {
    let found = crew(daemon)?.project(&params.project)?;
    if !found.accounts().contains(&params.account) {
        return Err(ApiError::invalid_request("not a member of the project")
            .with_param("reason", "unknown_member"));
    }
    let id = params.folder;
    let record = daemon
        .store
        .call(move |store| store.folder(id))
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    if !super::folder::holds_one(&record, &found.view.folders) {
        return Err(
            ApiError::invalid_request("the folder holds none of the project's")
                .with_param("reason", "not_the_projects"),
        );
    }
    let view = crate::handlers::folders::give(daemon, record, params.account).await?;
    crew(daemon)?.members_changed();
    Ok(view)
}

pub(crate) async fn workers(daemon: &Arc<Daemon>) -> Result<Vec<CrewWorker>, ApiError> {
    crew(daemon)?.workers().await
}

pub(crate) async fn end_rest(
    daemon: &Arc<Daemon>,
    params: EndTeamRest,
) -> Result<Vec<CrewWorker>, ApiError> {
    crew(daemon)?.end_rest(params).await
}

pub(crate) async fn goals(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<Vec<CrewGoal>, ApiError> {
    crew(daemon)?.goals(&params.project)
}

pub(crate) async fn start_goal(
    daemon: &Arc<Daemon>,
    params: StartCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.start_goal(params).await
}

pub(crate) async fn open_goal(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.open_goal(&params.goal).await
}

pub(crate) async fn send_goal(
    daemon: &Arc<Daemon>,
    params: SendCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.send_goal(params).await
}

pub(crate) async fn update_goal(
    daemon: &Arc<Daemon>,
    params: UpdateCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.update_goal(params).await
}

pub(crate) async fn stop_goal(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.stop_goal(&params.goal).await
}

pub(crate) async fn land_goal(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    let crew = Arc::clone(crew(daemon)?);
    finish(daemon, async move {
        crew.land_goal_by(&params.goal, By::You, true).await
    })
    .await
}

pub(crate) async fn tasks(
    daemon: &Arc<Daemon>,
    params: CrewTasksQuery,
) -> Result<CrewTaskPage, ApiError> {
    crew(daemon)?.tasks(params).await
}

pub(crate) async fn task_detail(
    daemon: &Arc<Daemon>,
    params: CrewTaskTarget,
) -> Result<CrewTaskDetail, ApiError> {
    crew(daemon)?.task_detail(&params.task).await
}

pub(crate) async fn old_worktrees(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewOldWorktrees, ApiError> {
    crew(daemon)?.old_worktrees(&params.project).await
}

pub(crate) async fn clean_old_worktrees(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewOldWorktrees, ApiError> {
    crew(daemon)?.clean_old_worktrees(&params.project).await
}

pub(crate) async fn transcript(
    daemon: &Arc<Daemon>,
    params: TeamTranscriptQuery,
) -> Result<TeamTranscript, ApiError> {
    crew(daemon)?.transcript(params).await
}

pub(crate) async fn add_image(
    daemon: &Arc<Daemon>,
    params: AddTeamImage,
) -> Result<TeamImageAdded, ApiError> {
    crew(daemon)?.add_image(params).await
}

pub(crate) async fn send(daemon: &Arc<Daemon>, params: SendCrewTask) -> Result<CrewSent, ApiError> {
    let sent = crew(daemon)?
        .send(
            &params.task,
            CrewSpeaker::You,
            &params.text,
            &params.images,
            params.interrupt,
        )
        .await?;
    daemon.crew.person_started(&params.task);
    Ok(sent)
}

pub(crate) async fn answer(
    daemon: &Arc<Daemon>,
    params: AnswerCrewTask,
) -> Result<CrewTask, ApiError> {
    let task = params.task.clone();
    let answered = crew(daemon)?.answer(params, CrewSpeaker::You).await?;
    daemon.crew.person_started(&task);
    Ok(answered)
}

pub(crate) async fn stop_task(
    daemon: &Arc<Daemon>,
    params: CrewTaskTarget,
) -> Result<CrewTask, ApiError> {
    crew(daemon)?.stop_task_by(&params.task, By::You).await
}

pub(crate) async fn move_task(
    daemon: &Arc<Daemon>,
    params: MoveCrewTask,
) -> Result<CrewTask, ApiError> {
    let moved = crew(daemon)?.move_task_by(&params, None, By::You).await?;
    daemon.crew.person_started(&params.task);
    Ok(moved)
}

pub(crate) async fn merge_tasks(
    daemon: &Arc<Daemon>,
    params: MergeCrewTasks,
) -> Result<Vec<CrewMerge>, ApiError> {
    if params.tasks.len() > MAX_MERGES {
        return Err(ApiError::invalid_request(format!(
            "merge at most {MAX_MERGES} tasks at once"
        )));
    }
    let crew = Arc::clone(crew(daemon)?);
    finish(daemon, async move {
        crew.merge_tasks_by(&params.tasks, By::You).await
    })
    .await
}

pub(crate) async fn close_task(
    daemon: &Arc<Daemon>,
    params: CloseCrewTask,
) -> Result<CrewTask, ApiError> {
    let crew = Arc::clone(crew(daemon)?);
    finish(daemon, async move {
        crew.close_task_by(&params.task, params.how, By::You).await
    })
    .await
}

pub(crate) async fn lineups(
    daemon: &Arc<Daemon>,
    params: CrewLineupQuery,
) -> Result<Vec<CrewLineup>, ApiError> {
    crew(daemon)?.lineups(&params.project).await
}

pub(crate) async fn apply_lineup(
    daemon: &Arc<Daemon>,
    params: ApplyCrewLineup,
) -> Result<CrewLineup, ApiError> {
    let applied = crew(daemon)?
        .apply_lineup(&params.lineup, params.members, TeamActor::User, None)
        .await?;
    daemon.crew.person_acted(&applied.goal);
    Ok(applied)
}

pub(crate) async fn dismiss_lineup(
    daemon: &Arc<Daemon>,
    params: CrewLineupTarget,
) -> Result<CrewLineup, ApiError> {
    crew(daemon)?.dismiss_lineup(&params.lineup).await
}

pub(crate) async fn pause_all(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    crew(daemon)?.pause_all().await
}

pub(crate) async fn resume_all(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    crew(daemon)?.resume_all().await
}

pub(crate) async fn pause_state(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    Ok(crew(daemon)?.pause_state())
}
