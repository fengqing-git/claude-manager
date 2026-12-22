//! What the second phone version has 協作 do (remote.md, 第二期契約): the same steps as the
//! app's (`crew::person`). A phone names a worktree or a job by the id it was shown; a command
//! it approves must have been shown whole; an agent changes only in its model and effort, among
//! those it offers.

use std::sync::Arc;

use cm_proto as local;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewBatchOutcome, CrewBatchResult, CrewCommandText,
    CrewRefusal, Missing,
};

use super::errors::{refusal_of, to_phone};
use super::look;
use super::said::{said, said_to_lead_as};
use crate::crew::person;
use crate::remote::crew::Crews;
use crate::remote::crew::view::{View, job_from, words, worktree_id};

fn local_error(error: local::ApiError) -> ApiError {
    to_phone(&error)
}

fn unexpected() -> ApiError {
    ApiError::Internal
}

/// The answer to an action the second phone version added; `None` for any other request.
pub(super) async fn carry_out(
    crews: &Arc<dyn Crews>,
    view: &View,
    request: ApiRequest,
) -> Option<Result<ApiResponse, ApiError>> {
    let crew = &view.crew;
    Some(match request {
        ApiRequest::AnswerCrewAsk(answer) => answer_ask(view, answer).await,
        ApiRequest::DismissCrewAsk(dismiss) => crew
            .dismiss_ask(local::CrewAskTarget {
                goal: dismiss.goal,
                ask: dismiss.ask,
            })
            .await
            .map(|goal| ApiResponse::DismissCrewAsk(view.goal(&goal)))
            .map_err(local_error),
        ApiRequest::SendBackCrewReview(send) => send_back(view, send).await,
        ApiRequest::ForkCrewTask(fork) => forked(view, fork).await,
        ApiRequest::CrewBatch(batch) => batched(view, batch).await,
        ApiRequest::HandInCrewTask(hand_in) => handed_in(view, hand_in).await,
        ApiRequest::CancelCrewWatch(cancel) => crew
            .cancel_watch(&cancel.watch)
            .await
            .map(|watch| ApiResponse::CancelCrewWatch(view.watch(&watch)))
            .map_err(local_error),
        ApiRequest::StopCrewJob(stop) => crew
            .stop_job(&stop.project, &job_from(&stop.job))
            .await
            .map(|job| ApiResponse::StopCrewJob(view.job(&job)))
            .map_err(local_error),
        ApiRequest::OpenCrewGoalAnew(open) => crew
            .open_goal_anew(&open.goal)
            .await
            .map(|goal| ApiResponse::OpenCrewGoalAnew(view.goal(&goal)))
            .map_err(local_error),
        ApiRequest::ApproveCrewCommand(approve) => approved(view, approve).await,
        ApiRequest::RemoveCrewWorktree(remove) => removed(view, remove).await,
        ApiRequest::CleanCrewOldWorktrees(clean) => crew
            .clean_old_worktrees(&clean.project)
            .await
            .map(|old| ApiResponse::CleanCrewOldWorktrees(view.old_worktrees(&clean.project, &old)))
            .map_err(local_error),
        ApiRequest::SetCrewAgentChoice(set) => agent_choice(crews, view, set).await,
        _ => return None,
    })
}

/// What the person says to 駕駛員, held to what they may say there.
async fn answer_ask(
    view: &View,
    answer: cm_remote::api::AnswerCrewAsk,
) -> Result<ApiResponse, ApiError> {
    let answer = local::AnswerCrewAsk {
        goal: answer.goal,
        ask: answer.ask,
        answer: said_to_lead_as("answer", &answer.answer)?,
    };
    let goal = person::answer_ask(&view.crew, answer)
        .await
        .map_err(local_error)?;
    Ok(ApiResponse::AnswerCrewAsk(view.goal(&goal)))
}

async fn send_back(
    view: &View,
    send: cm_remote::api::SendBackCrewReview,
) -> Result<ApiResponse, ApiError> {
    let send = local::SendBackCrewReview {
        task: send.task,
        comments: send.comments,
        note: said_if("note", send.note.as_deref())?,
    };
    let task = person::send_back(&view.crew, send)
        .await
        .map_err(local_error)?;
    Ok(ApiResponse::SendBackCrewReview(view.task(&task)))
}

async fn forked(view: &View, fork: cm_remote::api::ForkCrewTask) -> Result<ApiResponse, ApiError> {
    let fork = local::ForkCrewTask {
        task: fork.task,
        direction: said("direction", &fork.direction)?,
        member: fork.member,
    };
    let task = person::fork_task(&view.crew, fork)
        .await
        .map_err(local_error)?;
    Ok(ApiResponse::ForkCrewTask(view.task(&task)))
}

async fn handed_in(
    view: &View,
    hand_in: cm_remote::api::HandInCrewTask,
) -> Result<ApiResponse, ApiError> {
    let step = words::hand_in_step_from(hand_in.step).ok_or_else(unexpected)?;
    let change = local::ChangeCrewHandIn {
        task: hand_in.task,
        step,
        reason: said_if("reason", hand_in.reason.as_deref())?,
        commit: hand_in.commit,
    };
    let task = person::change_hand_in(&view.crew, change)
        .await
        .map_err(local_error)?;
    Ok(ApiResponse::HandInCrewTask(view.task(&task)))
}

/// The worktree the phone was shown by that id; the answer is the list's first page.
async fn removed(
    view: &View,
    remove: cm_remote::api::RemoveCrewWorktree,
) -> Result<ApiResponse, ApiError> {
    let listed = view
        .crew
        .worktrees(&remove.project)
        .await
        .map_err(local_error)?;
    let path = listed
        .items
        .iter()
        .find(|entry| worktree_id(&entry.path) == remove.id)
        .map(|entry| entry.path.clone())
        .ok_or(ApiError::NotFound {
            what: Missing::Worktree,
        })?;
    let project = remove.project.clone();
    let remove = local::RemoveCrewWorktree {
        project: remove.project,
        path,
        unmerged: remove.unmerged,
    };
    person::remove_worktree(&view.crew, remove)
        .await
        .map_err(|error| removal_refused(&error))?;
    look::worktrees(view, &project, None)
        .await
        .map(ApiResponse::RemoveCrewWorktree)
}

/// Its task is under way or handed in; or its work is not merged and the phone did not say
/// `unmerged`, which it may after it asked the person again.
fn removal_refused(error: &local::ApiError) -> ApiError {
    let crew = |reason, field: Option<&str>| ApiError::Crew {
        reason,
        field: field.map(str::to_owned),
        line: None,
    };
    match (error.code, error.param("reason")) {
        (local::ErrorCode::Conflict, Some("active")) => crew(CrewRefusal::Active, None),
        (local::ErrorCode::Conflict, Some("unmerged")) => {
            crew(CrewRefusal::NotNow, Some("unmerged"))
        }
        _ => local_error(error.clone()),
    }
}

fn said_if(field: &str, text: Option<&str>) -> Result<Option<String>, ApiError> {
    text.map(|text| said(field, text)).transpose()
}

/// Each task answers for itself, by the word the app's page has for why it was not done.
async fn batched(view: &View, batch: cm_remote::api::CrewBatch) -> Result<ApiResponse, ApiError> {
    let action = words::batch_from(batch.action).ok_or_else(unexpected)?;
    let how = match batch.how {
        None => None,
        Some(how) => Some(words::closed_from(how).ok_or_else(unexpected)?),
    };
    let text = said_if("text", batch.text.as_deref())?;
    let batch = local::CrewBatch {
        tasks: batch.tasks,
        action,
        text,
        how,
        member: batch.member,
    };
    let outcomes = person::batch(&view.crew, batch)
        .await
        .map_err(local_error)?;
    Ok(ApiResponse::CrewBatch(CrewBatchResult {
        outcomes: outcomes
            .into_iter()
            .map(|outcome| CrewBatchOutcome {
                reason: outcome.error.is_some().then(|| {
                    outcome
                        .reason
                        .as_deref()
                        .and_then(refusal_of)
                        .unwrap_or(CrewRefusal::NotNow)
                }),
                id: outcome.id,
            })
            .collect(),
    }))
}

/// Only a command the phone could show whole, and only the question it was shown for.
async fn approved(
    view: &View,
    approve: cm_remote::api::ApproveCrewCommand,
) -> Result<ApiResponse, ApiError> {
    let crew = &view.crew;
    let task = crew.task_view(&approve.task).await.map_err(local_error)?;
    may_decide(task.question.as_ref(), &approve.question)?;
    let approve = local::ApproveCrewCommand {
        task: approve.task,
        question: approve.question,
        approve: approve.approve,
        note: said_if("note", approve.note.as_deref())?,
        // Only a session given `crew3`, and only with a yes; the person confirmed it on the phone.
        always: approve.always && approve.approve,
    };
    let task = person::approve(crew, approve).await.map_err(local_error)?;
    Ok(ApiResponse::ApproveCrewCommand(view.task(&task)))
}

/// Whether a phone decides on `question`: the task asks it now, for a command it showed whole.
fn may_decide(question: Option<&local::CrewQuestion>, id: &str) -> Result<(), ApiError> {
    let refused = |reason| ApiError::Crew {
        reason,
        field: Some("question".to_owned()),
        line: None,
    };
    let question = question
        .filter(|question| question.id == id)
        .ok_or_else(|| refused(CrewRefusal::Answered))?;
    let command = question
        .command
        .as_deref()
        .filter(|_| question.kind == Some(local::CrewQuestionKind::Command))
        .ok_or_else(|| ApiError::Invalid {
            field: "question".to_owned(),
        })?;
    if CrewCommandText::of(command).is_whole() {
        Ok(())
    } else {
        Err(refused(CrewRefusal::NeedsPerson))
    }
}

/// The agent's model and effort, among those it offers; the rest of it stays as it is.
async fn agent_choice(
    crews: &Arc<dyn Crews>,
    view: &View,
    set: cm_remote::api::SetCrewAgentChoice,
) -> Result<ApiResponse, ApiError> {
    if !view
        .crew
        .projects()
        .iter()
        .any(|found| found.id == set.project)
    {
        return Err(ApiError::NotFound {
            what: Missing::Project,
        });
    }
    let agents = crews.agents().await.map_err(local_error)?;
    let agent = agents
        .into_iter()
        .find(|agent| agent.id == set.agent)
        .ok_or(ApiError::NotFound {
            what: Missing::Agent,
        })?;
    let worker = local::TeamMemberRef::Agent(agent.id.clone());
    let offered = crews.choices(&worker).await.map_err(local_error)?;
    let model = offered
        .models
        .iter()
        .find(|offer| set.model.as_deref() == Some(offer.id.as_str()));
    // What it is set to already may be the full name of a model listed by its alias: the team
    // checks that against what the agent says.
    let is_kept = set.model == agent.model;
    if set.model.is_some() && model.is_none() && !is_kept && !offered.models.is_empty() {
        return Err(ApiError::Invalid {
            field: "model".to_owned(),
        });
    }
    let efforts: Vec<&String> = match model {
        Some(model) => model.efforts.iter().collect(),
        None => offered
            .models
            .iter()
            .flat_map(|offer| &offer.efforts)
            .collect(),
    };
    let is_offered = |effort: &str| efforts.iter().any(|offer| offer.as_str() == effort);
    if set
        .effort
        .as_deref()
        .is_some_and(|effort| !is_offered(effort))
        && !efforts.is_empty()
    {
        return Err(ApiError::Invalid {
            field: "effort".to_owned(),
        });
    }
    let update = local::UpdateHostAgent {
        agent: agent.id,
        name: agent.name,
        program: agent.program,
        args: agent.args,
        model: set.model,
        effort: set.effort,
        concurrency: agent.concurrency,
        codex_home: agent.codex_home,
    };
    let changed = crews.update_agent(update).await.map_err(local_error)?;
    Ok(ApiResponse::SetCrewAgentChoice(view.agent(&changed)))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn asking(command: &str) -> local::CrewQuestion {
        serde_json::from_value(json!({
            "id": "q1", "text": "May I?", "to": "you", "at": "2026-12-05T08:00:00Z",
            "kind": "command", "command": command,
        }))
        .expect("a question")
    }

    #[test]
    fn a_phone_decides_only_on_a_command_it_showed_whole_and_asked_now() {
        let whole = asking(&"x".repeat(1000));
        assert_eq!(may_decide(Some(&whole), "q1"), Ok(()));
        let refused = |reason| {
            Err(ApiError::Crew {
                reason,
                field: Some("question".into()),
                line: None,
            })
        };
        let cut = asking(&"x".repeat(1001));
        assert_eq!(
            may_decide(Some(&cut), "q1"),
            refused(CrewRefusal::NeedsPerson)
        );
        assert_eq!(
            may_decide(Some(&whole), "q2"),
            refused(CrewRefusal::Answered)
        );
        assert_eq!(may_decide(None, "q1"), refused(CrewRefusal::Answered));
        let mut words = whole.clone();
        words.kind = None;
        assert_eq!(
            may_decide(Some(&words), "q1"),
            Err(ApiError::Invalid {
                field: "question".into()
            })
        );
    }
}
