//! What the person asks of the crew, in the app (`handlers`) or on a phone (`remote`): the same
//! steps either way. A plugin asks through the app's methods too (`plugins::host`): what it does
//! is recorded as that plugin's (`asker`), and what only the person decides it may not.

use std::sync::Arc;

use cm_proto::{
    AnswerCrewAsk, AnswerCrewTask, ApiError, ApplyCrewLineup, ApproveCrewCommand,
    ApproveCrewCommands, ChangeCrewHandIn, CloseCrewTask, CrewAskTarget, CrewBatch,
    CrewBatchAction, CrewBatchOutcome, CrewClearedWorktrees, CrewGoal, CrewGoalTarget,
    CrewHandbook, CrewLineup, CrewLineupTarget, CrewMerge, CrewProject, CrewProjectTarget,
    CrewSent, CrewSpeaker, CrewTask, CrewTaskTarget, CrewWatch, CrewWatchTarget, CrewWorktrees,
    ForkCrewTask, GiveCrewFolder, HoldCrewMember, MergeCrewTasks, MoveCrewTask, OpenCrewGoal,
    RemoveCrewWorktree, SendBackCrewReview, SendCrewTask, SetCrewHandbook, TeamActor,
    TeamsPauseState, UpdateCrewGoal,
};
use cm_store::FolderRecord;

use super::Crew;
use super::actions::By;
use super::asker::only_the_person;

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
    let by = By::asking()?;
    if by.is_person() {
        crew.look_at_sign_in_of(&params.task);
    }
    let sent = crew
        .send(
            &params.task,
            &by,
            &params.text,
            &params.images,
            params.interrupt,
        )
        .await?;
    started(crew, &by, &params.task);
    Ok(sent)
}

/// The person had `task` go on: what waits for them in its goal goes on too. A plugin's doing is
/// not theirs.
fn started(crew: &Crew, by: &By, task: &str) {
    if by.is_person() {
        crew.person_started(task);
    }
}

pub(crate) async fn answer(crew: &Arc<Crew>, params: AnswerCrewTask) -> Result<CrewTask, ApiError> {
    only_the_person("answers a member's question")?;
    let task = params.task.clone();
    let answered = crew.answer(params, CrewSpeaker::You).await?;
    crew.person_started(&task);
    Ok(answered)
}

pub(crate) async fn stop_task(
    crew: &Arc<Crew>,
    params: CrewTaskTarget,
) -> Result<CrewTask, ApiError> {
    crew.stop_task_by(&params.task, By::asking()?).await
}

pub(crate) async fn move_task(
    crew: &Arc<Crew>,
    params: MoveCrewTask,
) -> Result<CrewTask, ApiError> {
    let by = By::asking()?;
    let moved = crew.move_task_by(&params, None, by.clone()).await?;
    started(crew, &by, &params.task);
    Ok(moved)
}

pub(crate) async fn merge_tasks(
    crew: &Arc<Crew>,
    params: MergeCrewTasks,
) -> Result<Vec<CrewMerge>, ApiError> {
    only_the_person("merges tasks")?;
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
    let by = By::asking()?;
    // A discarded task's branch goes with its work, which only the person lets go.
    if !by.is_person() && params.how == cm_proto::CrewClosedHow::Discarded {
        return Err(
            super::asker::only_the_persons("lets work that is not merged go")
                .with_param("field", "how"),
        );
    }
    let closing = Arc::clone(crew);
    finish(crew, async move {
        closing
            .close_task_by(&params.task, params.how, params.keep_worktree, by)
            .await
    })
    .await
}

pub(crate) async fn land_goal(
    crew: &Arc<Crew>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    only_the_person("lands a goal")?;
    let landing = Arc::clone(crew);
    finish(crew, async move {
        landing.land_goal_by(&params.goal, By::You, true).await
    })
    .await
}

/// The person sets aside what blocks the goal's landing.
pub(crate) async fn dismiss_landing(
    crew: &Arc<Crew>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    only_the_person("sets aside what is in the way of landing")?;
    crew.dismiss_landing(&params.goal).await
}

pub(crate) async fn apply_lineup(
    crew: &Arc<Crew>,
    params: ApplyCrewLineup,
) -> Result<CrewLineup, ApiError> {
    only_the_person("decides a lineup")?;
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
    only_the_person("decides a lineup")?;
    crew.dismiss_lineup(&params.lineup).await
}

pub(crate) async fn set_handbook(
    crew: &Arc<Crew>,
    params: SetCrewHandbook,
) -> Result<CrewHandbook, ApiError> {
    only_the_person("changes the handbook")?;
    crew.set_handbook(&params.project, &params.text, TeamActor::User)
        .await
}

pub(crate) async fn batch(
    crew: &Arc<Crew>,
    params: CrewBatch,
) -> Result<Vec<CrewBatchOutcome>, ApiError> {
    let by = By::asking()?;
    let goes_on = matches!(
        params.action,
        CrewBatchAction::Send | CrewBatchAction::Move | CrewBatchAction::Continue
    );
    if goes_on && by.is_person() {
        for task in &params.tasks {
            crew.look_at_sign_in_of(task);
        }
    }
    let batching = Arc::clone(crew);
    let acting = by.clone();
    let outcomes = finish(crew, async move { batching.batch(params, acting).await }).await?;
    for outcome in outcomes
        .iter()
        .filter(|outcome| goes_on && outcome.error.is_none())
    {
        started(crew, &by, &outcome.id);
    }
    Ok(outcomes)
}

pub(crate) async fn fork_task(
    crew: &Arc<Crew>,
    params: ForkCrewTask,
) -> Result<CrewTask, ApiError> {
    let by = By::asking()?;
    let forking = Arc::clone(crew);
    let acting = by.clone();
    let forked = finish(crew, async move { forking.fork_task(params, acting).await }).await?;
    started(crew, &by, &forked.id);
    Ok(forked)
}

pub(crate) async fn change_hand_in(
    crew: &Arc<Crew>,
    params: ChangeCrewHandIn,
) -> Result<CrewTask, ApiError> {
    only_the_person("hands work in or takes it back")?;
    let changing = Arc::clone(crew);
    finish(crew, async move {
        changing.change_hand_in(params, TeamActor::User).await
    })
    .await
}

pub(crate) async fn remove_worktree(
    crew: &Arc<Crew>,
    params: RemoveCrewWorktree,
) -> Result<CrewWorktrees, ApiError> {
    let removing = Arc::clone(crew);
    finish(crew, async move { removing.remove_worktree(params).await }).await
}

pub(crate) async fn clear_closed_worktrees(
    crew: &Arc<Crew>,
    params: CrewProjectTarget,
) -> Result<CrewClearedWorktrees, ApiError> {
    let clearing = Arc::clone(crew);
    finish(crew, async move {
        clearing.clear_closed_worktrees(&params.project).await
    })
    .await
}

pub(crate) async fn answer_ask(
    crew: &Arc<Crew>,
    params: AnswerCrewAsk,
) -> Result<CrewGoal, ApiError> {
    only_the_person("answers the pilot's questions")?;
    let goal = crew.answer_ask(params).await?;
    crew.person_acted(&goal.id);
    Ok(goal)
}

pub(crate) async fn approve(
    crew: &Arc<Crew>,
    params: ApproveCrewCommand,
) -> Result<CrewTask, ApiError> {
    only_the_person("approves a command")?;
    let task = crew.approve(params, CrewSpeaker::You).await?;
    crew.person_started(&task.id);
    Ok(task)
}

/// Several commands decided the same way; each that took goes on.
pub(crate) async fn approve_many(
    crew: &Arc<Crew>,
    params: ApproveCrewCommands,
) -> Result<Vec<CrewBatchOutcome>, ApiError> {
    let approving = Arc::clone(crew);
    let outcomes = finish(crew, async move { approving.approve_many(params).await }).await?;
    for outcome in outcomes.iter().filter(|outcome| outcome.error.is_none()) {
        crew.person_started(&outcome.id);
    }
    Ok(outcomes)
}

pub(crate) async fn send_back(
    crew: &Arc<Crew>,
    params: SendBackCrewReview,
) -> Result<CrewTask, ApiError> {
    let by = By::asking()?;
    let task = crew.send_back(params, &by).await?;
    started(crew, &by, &task.id);
    Ok(task)
}

/// Stops the goal: its 駕駛員's turn, what it watches and every task of it that works or waits.
/// Its news waits for the person, whoever stopped it.
pub(crate) async fn stop_goal(
    crew: &Arc<Crew>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    crew.stop_goal_by(&params.goal, &By::asking()?).await
}

/// Opens the goal's conversation. A plugin neither goes against the person's stop nor goes
/// ahead of them, and only the person has it start anew.
pub(crate) async fn open_goal(
    crew: &Arc<Crew>,
    params: OpenCrewGoal,
) -> Result<CrewGoal, ApiError> {
    let by = By::asking()?;
    if params.anew {
        if !by.is_person() {
            return Err(super::asker::only_the_persons(
                "has a pilot go on in a new conversation",
            ));
        }
        crew.open_goal_anew(&params.goal).await
    } else if by.is_person() {
        crew.open_goal(&params.goal).await
    } else {
        crew.open_goal_for_plugin(&params.goal).await
    }
}

/// Renames or archives a goal. A plugin only archives: a goal's title goes into what its pilot
/// and members read as the person's.
pub(crate) async fn update_goal(
    crew: &Arc<Crew>,
    params: UpdateCrewGoal,
) -> Result<CrewGoal, ApiError> {
    let by = By::asking()?;
    if by.is_person() {
        return crew.update_goal(params).await;
    }
    if params.title.is_some() {
        return Err(super::asker::only_the_persons("names a goal"));
    }
    if params.base.is_some() {
        return Err(super::asker::only_the_persons(
            "chooses the branch a goal starts from",
        ));
    }
    crew.archive_goal_for_plugin(params, &by).await
}

pub(crate) async fn pause_all(crew: &Arc<Crew>) -> Result<TeamsPauseState, ApiError> {
    crew.pause_all_by(&By::asking()?).await
}

/// A plugin resumes only what it paused itself.
pub(crate) async fn resume_all(crew: &Arc<Crew>) -> Result<TeamsPauseState, ApiError> {
    crew.resume_all_by(&By::asking()?).await
}

/// A plugin holds a card that does tasks, and lets go of one only it held.
pub(crate) async fn hold_member(
    crew: &Arc<Crew>,
    params: HoldCrewMember,
) -> Result<CrewProject, ApiError> {
    crew.hold_member_by(params, &By::asking()?).await
}

pub(crate) async fn cancel_watch(
    crew: &Arc<Crew>,
    params: CrewWatchTarget,
) -> Result<CrewWatch, ApiError> {
    crew.cancel_watch_by(&params.watch, &By::asking()?).await
}

/// A plugin sets aside a report's line, never 駕駛員's question or a new goal's notice.
pub(crate) async fn dismiss_ask(
    crew: &Arc<Crew>,
    params: CrewAskTarget,
) -> Result<CrewGoal, ApiError> {
    crew.dismiss_ask_by(params, &By::asking()?).await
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
