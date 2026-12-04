//! What the person asks of the crew, in the app (`handlers`) or on a phone (`remote`): the same
//! steps either way.

use std::sync::Arc;

use cm_proto::{
    AnswerCrewTask, ApiError, ApplyCrewLineup, CloseCrewTask, CrewGoal, CrewGoalTarget,
    CrewHandbook, CrewLineup, CrewLineupTarget, CrewMerge, CrewSent, CrewSpeaker, CrewTask,
    CrewTaskTarget, GiveCrewFolder, MergeCrewTasks, MoveCrewTask, SendCrewTask, SetCrewHandbook,
    TeamActor,
};
use cm_store::FolderRecord;

use super::Crew;
use super::actions::By;

/// Most tasks merged in one call.
const MAX_MERGES: usize = 50;

/// Git that stopping the daemon waits for.
async fn finish<T: Send + 'static>(
    crew: &Arc<Crew>,
    work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
) -> Result<T, ApiError> {
    crew.finish(work).await.unwrap_or_else(|| {
        Err(ApiError::internal(
            "it failed inside Claude Manager; look how the task stands before trying again",
        ))
    })
}

pub(crate) async fn send(crew: &Arc<Crew>, params: SendCrewTask) -> Result<CrewSent, ApiError> {
    let sent = crew
        .send(
            &params.task,
            CrewSpeaker::You,
            &params.text,
            &params.images,
            params.interrupt,
        )
        .await?;
    crew.person_started(&params.task);
    Ok(sent)
}

pub(crate) async fn answer(crew: &Arc<Crew>, params: AnswerCrewTask) -> Result<CrewTask, ApiError> {
    let task = params.task.clone();
    let answered = crew.answer(params, CrewSpeaker::You).await?;
    crew.person_started(&task);
    Ok(answered)
}

pub(crate) async fn stop_task(
    crew: &Arc<Crew>,
    params: CrewTaskTarget,
) -> Result<CrewTask, ApiError> {
    crew.stop_task_by(&params.task, By::You).await
}

pub(crate) async fn move_task(
    crew: &Arc<Crew>,
    params: MoveCrewTask,
) -> Result<CrewTask, ApiError> {
    let moved = crew.move_task_by(&params, None, By::You).await?;
    crew.person_started(&params.task);
    Ok(moved)
}

pub(crate) async fn merge_tasks(
    crew: &Arc<Crew>,
    params: MergeCrewTasks,
) -> Result<Vec<CrewMerge>, ApiError> {
    if params.tasks.len() > MAX_MERGES {
        return Err(ApiError::invalid_request(format!(
            "merge at most {MAX_MERGES} tasks at once"
        )));
    }
    let merging = Arc::clone(crew);
    finish(crew, async move {
        merging.merge_tasks_by(&params.tasks, By::You).await
    })
    .await
}

pub(crate) async fn close_task(
    crew: &Arc<Crew>,
    params: CloseCrewTask,
) -> Result<CrewTask, ApiError> {
    let closing = Arc::clone(crew);
    finish(crew, async move {
        closing
            .close_task_by(&params.task, params.how, By::You)
            .await
    })
    .await
}

pub(crate) async fn land_goal(
    crew: &Arc<Crew>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    let landing = Arc::clone(crew);
    finish(crew, async move {
        landing.land_goal_by(&params.goal, By::You, true).await
    })
    .await
}

pub(crate) async fn apply_lineup(
    crew: &Arc<Crew>,
    params: ApplyCrewLineup,
) -> Result<CrewLineup, ApiError> {
    let applied = crew
        .apply_lineup(&params.lineup, params.members, TeamActor::User, None)
        .await?;
    crew.person_acted(&applied.goal);
    Ok(applied)
}

pub(crate) async fn dismiss_lineup(
    crew: &Arc<Crew>,
    params: CrewLineupTarget,
) -> Result<CrewLineup, ApiError> {
    crew.dismiss_lineup(&params.lineup).await
}

pub(crate) async fn set_handbook(
    crew: &Arc<Crew>,
    params: SetCrewHandbook,
) -> Result<CrewHandbook, ApiError> {
    crew.set_handbook(&params.project, &params.text, TeamActor::User)
        .await
}

/// The shared folder to give a member's account: one that holds a folder of the project's.
pub(crate) async fn folder_to_give(
    crew: &Arc<Crew>,
    params: &GiveCrewFolder,
) -> Result<FolderRecord, ApiError> {
    let found = crew.project(&params.project)?;
    if !found.accounts().contains(&params.account) {
        return Err(ApiError::invalid_request("not a member of the project")
            .with_param("reason", "unknown_member"));
    }
    let id = params.folder;
    let record = crew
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
    Ok(record)
}
