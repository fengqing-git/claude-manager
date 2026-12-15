//! One action over many tasks, each with its own outcome (`docs/crew.md`).

use std::collections::HashSet;
use std::sync::Arc;

use cm_proto::{
    ApiError, CrewBatch, CrewBatchAction, CrewBatchOutcome, CrewClosedHow, CrewTaskState,
    MAX_CREW_BATCH, MAX_CREW_MESSAGE_BYTES, MoveCrewTask,
};

use super::By;
use super::links::first_rank;
use crate::crew::Crew;
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::persist::{refused, task_not_found};
use crate::crew::run::CONTINUE;

/// What each task of a batch gets.
enum Action {
    Send(String),
    /// Left without waking a task that does not work now.
    Leave(String),
    Close(CrewClosedHow, bool),
    Move(String),
    Stop,
    First,
    Continue,
}

/// What 駕駛員's tools ask of a batch besides what `crew.batch` takes.
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::crew) struct Besides {
    /// `close` keeps the tasks' worktrees.
    pub(in crate::crew) keeps_worktree: bool,
    /// `send` leaves the message for when each task goes on.
    pub(in crate::crew) is_left: bool,
}

impl Crew {
    /// `crew.batch`.
    pub(in crate::crew) async fn batch(
        self: &Arc<Self>,
        params: CrewBatch,
        by: By,
    ) -> Result<Vec<CrewBatchOutcome>, ApiError> {
        self.batch_with(params, Besides::default(), by).await
    }

    /// `crew.batch`, and the lead's tools given `tasks`.
    pub(in crate::crew) async fn batch_with(
        self: &Arc<Self>,
        params: CrewBatch,
        besides: Besides,
        by: By,
    ) -> Result<Vec<CrewBatchOutcome>, ApiError> {
        let action = checked(&params, besides)?;
        let tasks = distinct(params.tasks)?;
        let crew = Arc::clone(self);
        self.finish(async move { crew.act_on(tasks, &action, by).await })
            .await
            .ok_or_else(|| ApiError::internal("the tasks could not all be acted on"))
    }

    /// One at a time and in their order, then one pass: nothing starts in between.
    async fn act_on(
        self: &Arc<Self>,
        tasks: Vec<String>,
        action: &Action,
        by: By,
    ) -> Vec<CrewBatchOutcome> {
        // 駕駛員 hears of many stops when it next speaks, not once for each.
        let by = match by {
            By::You | By::Plugin(_) if matches!(action, Action::Stop) && tasks.len() > 1 => {
                by.quietly()
            }
            by => by,
        };
        let done: Vec<(String, Result<(), ApiError>)> = {
            let _held = self.hold_passes();
            if matches!(action, Action::First) {
                self.put_first(&tasks).await
            } else {
                let mut done = Vec::with_capacity(tasks.len());
                for id in tasks {
                    let result = self.act(&id, action, &by).await;
                    done.push((id, result));
                }
                done
            }
        };
        self.pass().await;
        self.kick();
        let mut outcomes = Vec::with_capacity(done.len());
        for (id, result) in done {
            let task = match result {
                Ok(()) => self.task_view(&id).await,
                Err(error) => Err(error),
            };
            let (task, error) = match task {
                Ok(task) => (Some(task), None),
                Err(error) => (None, Some(error)),
            };
            outcomes.push(CrewBatchOutcome {
                id,
                task,
                reason: error.as_ref().map(reason_of),
                error: error.map(|error| error.message),
            });
        }
        outcomes
    }

    async fn act(self: &Arc<Self>, id: &str, action: &Action, by: &By) -> Result<(), ApiError> {
        match action {
            Action::Send(text) => {
                self.send(id, by, text, &[], false).await?;
            }
            Action::Leave(text) => {
                self.leave_message(id, by, text).await?;
            }
            Action::Close(how, keeps_worktree) => {
                self.close_task_by(id, *how, *keeps_worktree, by.clone())
                    .await?;
            }
            Action::Move(member) => {
                let params = MoveCrewTask {
                    task: id.to_owned(),
                    member: member.clone(),
                };
                self.move_task_by(&params, None, by.clone()).await?;
            }
            Action::Stop => {
                self.stop_task_by(id, by.clone()).await?;
            }
            Action::Continue => {
                let state = self.state().tasks.get(id).map(|task| task.state);
                if state != Some(CrewTaskState::Stopped) {
                    return Err(refused(&Refused("only a stopped task can go on like this")));
                }
                self.send(id, by, CONTINUE, &[], false).await?;
            }
            // Done for all of them at once.
            Action::First => {}
        }
        Ok(())
    }

    /// Ahead of everything that waits, in the order listed.
    async fn put_first(&self, tasks: &[String]) -> Vec<(String, Result<(), ApiError>)> {
        let results: Vec<(String, Result<(), ApiError>)> = {
            let mut state = self.state();
            let count = i64::try_from(tasks.len()).unwrap_or(i64::MAX);
            let first = first_rank(&state).saturating_add(1).saturating_sub(count);
            tasks
                .iter()
                .zip(0_i64..)
                .map(|(id, offset)| {
                    let result = match state.tasks.get_mut(id) {
                        Some(task)
                            if matches!(
                                task.state,
                                CrewTaskState::Waiting | CrewTaskState::Stopped
                            ) && !task.live.is_closing =>
                        {
                            task.rank = first.saturating_add(offset);
                            Ok(())
                        }
                        Some(_) => Err(refused(&Refused(
                            "only a task that waits or is stopped can go first",
                        ))),
                        None => Err(task_not_found(id)),
                    };
                    (id.clone(), result)
                })
                .collect()
        };
        for (id, result) in &results {
            if result.is_ok() {
                self.keep(id).await;
            }
        }
        if let Err(error) = self.recall_closed().await {
            tracing::warn!(code = %error.code, "could not read how the tasks they wait for were closed");
        }
        results
    }
}

/// The refusal reason the app has words for; the nearest one where the refusal names none.
fn reason_of(error: &ApiError) -> String {
    let reason = match error.param("reason") {
        Some(reason) => reason,
        None if error.param("what") == Some("member") => "worker_gone",
        None => "not_now",
    };
    reason.to_owned()
}

fn checked(params: &CrewBatch, besides: Besides) -> Result<Action, ApiError> {
    let given = |field: &'static str, value: &Option<String>, words: &str| {
        value
            .clone()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| invalid(field, "empty", words.to_owned()))
    };
    Ok(match params.action {
        // A text no task would take is refused once, for the whole call.
        CrewBatchAction::Send => {
            let text = validate::text(
                "text",
                &given("text", &params.text, "send needs text")?,
                MAX_CREW_MESSAGE_BYTES,
            )?;
            if besides.is_left {
                Action::Leave(text)
            } else {
                Action::Send(text)
            }
        }
        CrewBatchAction::Close => match params.how {
            Some(how @ (CrewClosedHow::Accepted | CrewClosedHow::Kept)) => {
                Action::Close(how, besides.keeps_worktree)
            }
            _ => {
                return Err(invalid(
                    "how",
                    "invalid",
                    "several tasks are closed as accepted or kept only",
                ));
            }
        },
        CrewBatchAction::Move => {
            Action::Move(given("member", &params.member, "move needs a member")?)
        }
        CrewBatchAction::Stop => Action::Stop,
        CrewBatchAction::First => Action::First,
        CrewBatchAction::Continue => Action::Continue,
    })
}

fn distinct(tasks: Vec<String>) -> Result<Vec<String>, ApiError> {
    if tasks.is_empty() || tasks.len() > MAX_CREW_BATCH {
        return Err(invalid(
            "tasks",
            "count",
            format!("tasks names 1 to {MAX_CREW_BATCH} tasks"),
        ));
    }
    let mut seen = HashSet::new();
    Ok(tasks
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect())
}
