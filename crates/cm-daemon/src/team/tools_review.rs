//! The tools that settle what came back: accept (one task or several), send back with
//! feedback, try again once what stopped a task is fixed, and answer a helper's question.

use std::sync::Arc;

use cm_proto::{TeamJobState, TeamSpeaker};
use serde_json::{Value, json};

use super::args::{
    self, AcceptArguments, Accepting, AnswerArguments, JobArguments, SendBackArguments, parse,
};
use super::orders::{admit, answer};
use super::refusal;
use super::view;
use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::stream;

pub(super) async fn accept(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: AcceptArguments = parse(arguments)?;
    let accepting = arguments.accepting()?;
    let note = arguments
        .note
        .as_deref()
        .map(|text| args::review(text, "note"))
        .transpose()?
        .flatten();
    caller.admitted(team).await?;
    let names = match accepting {
        Accepting::One(name) => {
            let id = accept_one(team, caller, &name, note).await?;
            let mut answer = answer(team, caller, &id).await?;
            let unblocked = unblocked_by(team, caller, &[id]);
            if !unblocked.is_empty() {
                answer["unblocked"] = json!(unblocked);
            }
            return Ok(answer);
        }
        Accepting::Many(names) => names,
    };
    // Each on its own: one that cannot be accepted does not hold back the others.
    let mut results = Vec::with_capacity(names.len());
    let mut accepted = Vec::new();
    for name in &names {
        match accept_one(team, caller, name, note.clone()).await {
            Ok(id) => {
                let mut result = answer(team, caller, &id).await?;
                result["accepted"] = json!(true);
                accepted.push(id);
                results.push(result);
            }
            Err(error) => results.push(json!({
                "job": stream::clean(name, 40),
                "accepted": false,
                "error": error,
            })),
        }
    }
    let mut answer = json!({
        "results": results,
        "accepted": accepted.len(),
        "refused": names.len() - accepted.len(),
    });
    let unblocked = unblocked_by(team, caller, &accepted);
    if !unblocked.is_empty() {
        answer["unblocked"] = json!(unblocked);
    }
    Ok(answer)
}

/// Accepts one task named by the main account; its id.
async fn accept_one(
    team: &Arc<Team>,
    caller: &Caller,
    name: &str,
    note: Option<String>,
) -> Result<String, String> {
    let id = view::find(team, caller, name)?;
    team.adopt_for_caller(&id, caller).await;
    let accepted = team.accept(&id, note, TeamSpeaker::Leader).await;
    refusal(accepted, name)?;
    Ok(id)
}

/// Tries a failed or paused task again once what stopped it is fixed: the same helper goes on
/// in the same conversation and branch, no feedback and no review round needed.
pub(super) async fn retry(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let JobArguments { job } = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &job)?;
    // Making a helper work again is handing it a task: the same limits apply.
    admit(team, caller).await?;
    team.adopt_for_caller(&id, caller).await;
    let retried = team.retry_by(&id, Some(TeamSpeaker::Leader)).await;
    refusal(retried, &job)?;
    let mut answer = answer(team, caller, &id).await?;
    let helper = worker_of(&answer).unwrap_or("its helper").to_owned();
    answer["next"] = json!(format!(
        "It goes back to {helper} in the same conversation and branch, ahead of new tasks of \
         its priority, with a note on why the last run stopped; it uses no review round. If it \
         stops the same way again, tell the user rather than trying again."
    ));
    Ok(answer)
}

pub(super) async fn send_back(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: SendBackArguments = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &arguments.job)?;
    let feedback = args::review(&arguments.feedback, "feedback")?
        .ok_or("feedback is empty: say what is wrong and what done looks like")?;
    // Making a helper work again is handing it a task.
    caller.admitted_to_hand(team).await?;
    team.adopt_for_caller(&id, caller).await;
    let sent = team.send_back(&id, feedback, TeamSpeaker::Leader).await;
    refusal(sent, &arguments.job)?;
    let mut answer = answer(team, caller, &id).await?;
    if let Some(helper) = worker_of(&answer) {
        answer["next"] = json!(format!(
            "It goes back to {helper} in the same conversation and branch, ahead of new tasks \
             of its priority, and returns to review when done."
        ));
    }
    Ok(answer)
}

pub(super) async fn answer_question(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let AnswerArguments { job, answer } = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &job)?;
    // Making a helper work again is handing it a task.
    caller.admitted_to_hand(team).await?;
    team.adopt_for_caller(&id, caller).await;
    let answered = team
        .answer_question(&id, None, &answer, TeamSpeaker::Leader)
        .await;
    refusal(answered, &job)?;
    self::answer(team, caller, &id).await
}

/// Waiting tasks that depended on one of `ids` and now wait for nothing else.
fn unblocked_by(team: &Team, caller: &Caller, ids: &[String]) -> Vec<String> {
    let board = team.board();
    let is_accepted = |dependency: &String| {
        board
            .get(dependency)
            .is_some_and(|entry| entry.job.state == TeamJobState::Done)
    };
    let mut unblocked: Vec<_> = board
        .entries()
        .map(|entry| &entry.job)
        .filter(|job| {
            caller.queue.holds(job)
                && job.state == TeamJobState::Queued
                && job
                    .depends_on
                    .iter()
                    .any(|dependency| ids.contains(dependency))
                && job.depends_on.iter().all(is_accepted)
        })
        .map(|job| (job.number, view::shown_id(job)))
        .collect();
    unblocked.sort();
    unblocked.into_iter().map(|(_, shown)| shown).collect()
}

/// Who works on the task in a snapshot: its helper, or a team's member.
fn worker_of(snapshot: &Value) -> Option<&str> {
    snapshot["helper"]
        .as_str()
        .or_else(|| snapshot["member"].as_str())
}
