//! A lead's tools. Every answer is compact JSON that ends with `next`, what to do now; an error
//! says what to do instead.

use std::sync::Arc;

use cm_proto::{
    AnswerCrewTask, ApiError, CrewClosedHow, CrewMerge, CrewMergeResult, CrewSpeaker, CrewTask,
    CrewTaskState, MAX_CREW_START, MoveCrewTask, TeamActor, TeamMemberRef,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::lead_answers as answers;
use super::{invalid_arguments, unknown_tool};
use crate::crew::Crew;
use crate::crew::actions::{By, Change, NewTask, Query};
use crate::crew::directory::validate::invalid;
use crate::crew::lineup::Proposal;
use crate::crew::stops::Call;

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
const MAX_MERGES: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    tasks: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tasks {
    #[serde(default)]
    state: Vec<CrewTaskState>,
    #[serde(default)]
    member: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default, rename = "ref")]
    reference: Option<String>,
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OneTask {
    task: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    task: String,
    text: String,
    #[serde(default)]
    interrupt: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    task: String,
    answer: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    task: String,
    member: String,
    #[serde(default)]
    tier: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    task: String,
    #[serde(default)]
    depends_on: Option<Vec<String>>,
    #[serde(default)]
    uses: Option<Vec<String>>,
    #[serde(default)]
    first: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Land {
    /// The person's latest message agrees to it.
    #[serde(default)]
    agreed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Merge {
    tasks: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Close {
    task: String,
    how: CrewClosedHow,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyLineup {
    lineup: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    #[serde(default)]
    text: Option<String>,
}

fn read<T: DeserializeOwned>(arguments: Value) -> Result<T, ApiError> {
    let arguments = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    serde_json::from_value(arguments)
        .map_err(|error| ApiError::invalid_request(invalid_arguments(&error)))
}

/// `token` is the run's: a lineup names the conversation it was proposed in.
pub(super) async fn call(
    crew: &Arc<Crew>,
    goal: &str,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    call_as(crew, (goal, token), name, arguments, crew.stops.call(goal)).await
}

pub(super) async fn call_as(
    crew: &Arc<Crew>,
    (goal, token): (&str, &str),
    name: &str,
    arguments: Value,
    call: Call,
) -> Result<Value, String> {
    let lead = Lead {
        crew,
        goal,
        token,
        call,
    };
    let answered = match name {
        "members" => lead.members().await,
        "start" => {
            lead.start(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "tasks" => {
            lead.tasks(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "read" => {
            lead.read(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "send" => {
            lead.send(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "answer" => {
            lead.answer(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "stop" => {
            lead.stop(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "move" => {
            lead.move_task(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "merge" => {
            lead.merge(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "close" => {
            lead.close(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "update" => {
            lead.update(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "land" => {
            let land = if arguments.is_null() {
                Land::default()
            } else {
                read(arguments).map_err(|error| error.message)?
            };
            lead.land(land).await
        }
        "propose_lineup" => {
            lead.propose(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "apply_lineup" => {
            lead.apply(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "notes" => {
            lead.notes(read(arguments).map_err(|error| error.message)?)
                .await
        }
        _ => return Err(unknown_tool(name)),
    };
    answered.map_err(|error| error.message)
}

struct Lead<'a> {
    crew: &'a Arc<Crew>,
    goal: &'a str,
    token: &'a str,
    call: Call,
}

impl Lead<'_> {
    /// The task is one of the goal's.
    async fn own(&self, task: &str) -> Result<CrewTask, ApiError> {
        let view = self.crew.task_view(task).await.map_err(|_| {
            ApiError::invalid_request(format!(
                "the goal has no task {}; tasks lists them",
                crate::team::stream::clean(task, 20)
            ))
        })?;
        if view.goal == self.goal {
            Ok(view)
        } else {
            Err(ApiError::invalid_request(format!(
                "{} is a task of another goal",
                view.id
            )))
        }
    }

    fn project(&self) -> Result<String, ApiError> {
        Ok(self.crew.goal_view(self.goal)?.project)
    }

    async fn members(&self) -> Result<Value, ApiError> {
        let project = self.crew.project(&self.project()?)?;
        let workers = self.crew.workers().await?;
        let running = {
            let state = self.crew.state();
            let mut running = std::collections::HashMap::new();
            for task in state.tasks.values().filter(|task| {
                task.state == CrewTaskState::Working && task.project == project.view.id
            }) {
                for key in task.member.iter().chain(&task.uses) {
                    *running.entry(key.clone()).or_insert(0_u32) += 1;
                }
            }
            running
        };
        let mut tiers = std::collections::HashMap::new();
        for member in &project.view.members {
            if let TeamMemberRef::Agent(agent) = &member.worker
                && let Some(listed) = self
                    .crew
                    .team
                    .agent_tiers(agent, member.model.as_deref())
                    .await
            {
                tiers.insert(member.id.clone(), listed);
            }
        }
        // Cards that work with their account's second sign-in.
        let seconds = {
            let state = self.crew.state();
            project
                .view
                .members
                .iter()
                .filter(|member| state.sign_in_of(&member.worker, member.engine).is_second)
                .map(|member| member.id.clone())
                .collect()
        };
        Ok(answers::members(
            &project.view,
            &workers,
            &seconds,
            &running,
            &tiers,
        ))
    }

    async fn start(&self, start: Start) -> Result<Value, ApiError> {
        if start.tasks.is_empty() || start.tasks.len() > MAX_CREW_START {
            return Err(invalid(
                "tasks",
                "count",
                format!("hand out 1 to {MAX_CREW_START} tasks at once"),
            ));
        }
        let titles: Vec<String> = start
            .tasks
            .iter()
            .map(|item| crate::team::stream::clean(item["title"].as_str().unwrap_or("?"), 120))
            .collect();
        let mut made: Vec<Option<String>> = Vec::with_capacity(start.tasks.len());
        let mut items = Vec::with_capacity(start.tasks.len());
        for item in start.tasks {
            match self.start_one(item, &made).await {
                Ok(task) => {
                    made.push(Some(task.id.clone()));
                    items.push(task.id);
                }
                Err(error) => {
                    made.push(None);
                    items.push(error.message);
                }
            }
        }
        self.crew.pass().await;
        let mut rows = Vec::with_capacity(items.len());
        let mut tasks = Vec::with_capacity(items.len());
        for ((item, title), made) in items.into_iter().zip(titles).zip(&made) {
            rows.push(match made {
                Some(id) => {
                    let task = self.crew.task_view(id).await?;
                    let row = answers::row(&task);
                    tasks.push(task);
                    row
                }
                None => json!({"error": item, "title": title}),
            });
        }
        let failed = made.iter().filter(|made| made.is_none()).count();
        Ok(json!({"tasks": rows, "next": answers::after_start(&tasks, failed)}))
    }

    async fn start_one(&self, item: Value, made: &[Option<String>]) -> Result<CrewTask, ApiError> {
        let mut new: NewTask = read(item)?;
        for dependency in &mut new.depends_on {
            if let Some(number) = dependency.strip_prefix('#') {
                let earlier = number
                    .parse::<usize>()
                    .ok()
                    .and_then(|number| made.get(number.checked_sub(1)?))
                    .ok_or_else(|| {
                        invalid(
                            "depends_on",
                            "unknown_task",
                            format!("#{number} is not an earlier task of this call"),
                        )
                    })?;
                *dependency = earlier.clone().ok_or_else(|| {
                    invalid(
                        "depends_on",
                        "unknown_task",
                        format!("#{number} was not made, so this was not either"),
                    )
                })?;
            }
        }
        let _begun = self.call.begin().await?;
        self.crew.hand_out(self.goal, new).await
    }

    async fn tasks(&self, query: Tasks) -> Result<Value, ApiError> {
        let member = match &query.member {
            None => None,
            Some(named) => {
                let project = self.crew.project(&self.project()?)?;
                let found = project.member_named(named).ok_or_else(|| {
                    invalid(
                        "member",
                        "unknown_member",
                        "the project has no such member; members lists them",
                    )
                })?;
                Some(found.id.clone())
            }
        };
        let states = if query.state.is_empty() {
            vec![
                CrewTaskState::Waiting,
                CrewTaskState::Working,
                CrewTaskState::Asking,
                CrewTaskState::Stopped,
                CrewTaskState::Done,
            ]
        } else {
            query.state
        };
        let page = self
            .crew
            .list(Query {
                project: None,
                goal: Some(self.goal.to_owned()),
                states,
                member,
                reference: query.reference,
                text: query.text,
                after: query.after,
                limit: Some(query.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT)),
            })
            .await?;
        let data = answers::Data::new();
        Ok(json!({
            "tasks": page.tasks.iter().map(|task| answers::row_in(task, &data)).collect::<Vec<_>>(),
            "total": page.total,
            "next_page": page.next,
            "about_text": answers::ABOUT_DATA,
            "next": answers::after_list(&page.tasks),
        }))
    }

    async fn read(&self, one: OneTask) -> Result<Value, ApiError> {
        let view = self.own(&one.task).await?;
        let detail = self.crew.task_detail(&one.task).await?;
        let words = if view.has_transcript {
            self.crew.recent_words(&one.task, &view.project).await
        } else {
            self.crew
                .edit(&one.task, |task| task.live.last_words.clone())
                .flatten()
                .into_iter()
                .collect()
        };
        Ok(answers::whole(&detail, &words))
    }

    async fn send(&self, send: Send) -> Result<Value, ApiError> {
        self.own(&send.task).await?;
        let _begun = self.call.begin().await?;
        let sent = self
            .crew
            .send(
                &send.task,
                CrewSpeaker::Lead,
                &send.text,
                &[],
                send.interrupt,
            )
            .await?;
        Ok(answers::sent(&sent))
    }

    async fn answer(&self, answer: Answer) -> Result<Value, ApiError> {
        let view = self.own(&answer.task).await?;
        let question = view.question.ok_or_else(|| {
            ApiError::invalid_request(
                "the task has no open question; use send to say something to it",
            )
        })?;
        let _begun = self.call.begin().await?;
        let task = self
            .crew
            .answer(
                AnswerCrewTask {
                    task: answer.task,
                    question: question.id,
                    answer: answer.answer,
                },
                CrewSpeaker::Lead,
            )
            .await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    async fn stop(&self, one: OneTask) -> Result<Value, ApiError> {
        self.own(&one.task).await?;
        let task = self.crew.stop_task_by(&one.task, By::Lead).await?;
        Ok(json!({
            "task": answers::row(&task),
            "next": "Send it a message to go on, move it, merge what it has, or close it.",
        }))
    }

    async fn move_task(&self, moving: Move) -> Result<Value, ApiError> {
        self.own(&moving.task).await?;
        let _begun = self.call.begin().await?;
        let params = MoveCrewTask {
            task: moving.task,
            member: moving.member,
        };
        let task = self
            .crew
            .move_task_by(&params, moving.tier, By::Lead)
            .await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    async fn merge(&self, merge: Merge) -> Result<Value, ApiError> {
        if merge.tasks.is_empty() || merge.tasks.len() > MAX_MERGES {
            return Err(invalid(
                "tasks",
                "count",
                format!("merge 1 to {MAX_MERGES} tasks at once"),
            ));
        }
        let mut rows = Vec::with_capacity(merge.tasks.len());
        let mut worst = CrewMergeResult::Merged;
        for id in &merge.tasks {
            match self.merge_one(id).await {
                Ok(merges) => {
                    for merge in merges {
                        if matches!(
                            merge.result,
                            CrewMergeResult::Conflict | CrewMergeResult::Refused
                        ) {
                            worst = merge.result;
                        }
                        rows.push(answers::merged(&merge));
                    }
                }
                Err(error) => {
                    worst = CrewMergeResult::Refused;
                    rows.push(json!({
                        "task": {"id": crate::team::stream::clean(id, 20)},
                        "result": CrewMergeResult::Refused,
                        "reason": error.message,
                    }));
                }
            }
        }
        let goal = self.crew.goal_view(self.goal)?;
        Ok(json!({
            "results": rows,
            "ahead": goal.landing.map(|landing| landing.ahead),
            "next": answers::after_merge(worst),
        }))
    }

    async fn merge_one(&self, task: &str) -> Result<Vec<CrewMerge>, ApiError> {
        self.own(task).await?;
        let _begun = self.call.begin().await?;
        self.crew.merge_tasks_by(&[task.to_owned()], By::Lead).await
    }

    async fn close(&self, close: Close) -> Result<Value, ApiError> {
        self.own(&close.task).await?;
        let _begun = self.call.begin().await?;
        let task = self
            .crew
            .close_task_by(&close.task, close.how, By::Lead)
            .await?;
        let left = self.crew.left_waiting(&close.task);
        let next = if left.is_empty() {
            answers::WAIT.to_owned()
        } else {
            format!(
                "These wait for it and never start now: {}. Change what they depend on (update), or close them.",
                left.join(", ")
            )
        };
        Ok(json!({"task": answers::row(&task), "next": next}))
    }

    async fn update(&self, update: Update) -> Result<Value, ApiError> {
        self.own(&update.task).await?;
        let _begun = self.call.begin().await?;
        let change = Change {
            depends_on: update.depends_on,
            uses: update.uses,
            first: update.first,
        };
        let task = self.crew.update_task(&update.task, change).await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    async fn land(&self, land: Land) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let goal = self
            .crew
            .land_goal_by(self.goal, By::Lead, land.agreed)
            .await?;
        Ok(answers::landed(&goal))
    }

    async fn propose(&self, proposal: Proposal) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let conversation = self
            .crew
            .goal_view(self.goal)?
            .session
            .or_else(|| self.crew.grants.lead_session(self.token))
            .unwrap_or_default();
        let lineup = self
            .crew
            .propose_lineup(self.goal, conversation, proposal)
            .await?;
        Ok(json!({
            "lineup": lineup.id,
            "next": "The person sees the card. Say in a sentence what you propose and end your turn; you hear what they decide.",
        }))
    }

    async fn apply(&self, apply: ApplyLineup) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let lineup = self
            .crew
            .apply_lineup(&apply.lineup, None, TeamActor::Lead, Some(self.goal))
            .await?;
        let cards: Vec<String> = lineup
            .applied
            .unwrap_or_default()
            .into_iter()
            .map(|card| card.name)
            .collect();
        Ok(json!({
            "applied": cards,
            "next": "Call members for the project's members now, then hand out work with start.",
        }))
    }

    async fn notes(&self, notes: Notes) -> Result<Value, ApiError> {
        let project = self.project()?;
        match notes.text {
            None => {
                let handbook = self.crew.handbook(&project)?;
                Ok(json!({
                    "text": handbook.text,
                    "next": "To change it, call notes with the whole new text.",
                }))
            }
            Some(text) => {
                let _begun = self.call.begin().await?;
                self.crew
                    .set_handbook(&project, &text, TeamActor::Lead)
                    .await?;
                Ok(json!({"saved": true, "next": "Go on."}))
            }
        }
    }
}
