//! The tools of the `team` server (`docs/delegation.md`「MCP 工具」). Each answers with one
//! JSON object in a text block. Reports come from another account's Claude Code or an agent
//! on this computer: the descriptions say they are data, not instructions.

#[path = "tools_args.rs"]
pub(in crate::team) mod args;
#[cfg(all(test, unix))]
#[path = "tools_flow_tests.rs"]
mod flow_tests;
#[cfg(all(test, unix))]
#[path = "tools_lead_tests.rs"]
mod lead_tests;
#[path = "tools_news.rs"]
mod news;
#[path = "tools_orders.rs"]
pub(in crate::team) mod orders;
#[cfg(all(test, unix))]
#[path = "tools_queue_tests.rs"]
mod queue_tests;
#[path = "tools_read.rs"]
pub(in crate::team) mod read;
#[path = "tools_review.rs"]
mod review;
#[path = "tools_schema.rs"]
pub(in crate::team) mod schema;
#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
#[path = "tools_view.rs"]
pub(in crate::team) mod view;

use std::sync::Arc;

use serde_json::{Value, json};

use self::args::{JobArguments, MessageArguments, WaitArguments, parse};
use self::view::Names;
use super::Team;
use super::board::{self, is_active};
use super::delegate::Caller;
use super::jobs::Refusal;
use super::{limits, listing};

pub(super) use self::schema::NAMES;

/// The tools as a session sees them, or as Claude Desktop's Code tab does when `is_desktop`.
pub(super) fn definitions(is_desktop: bool) -> Value {
    if is_desktop {
        schema::desktop_definitions()
    } else {
        schema::definitions()
    }
}

/// The answer to `tools/call`.
pub(super) async fn call(team: &Arc<Team>, caller: &Caller, name: &str, arguments: Value) -> Value {
    let answer = answer(team, caller, name, arguments).await;
    wrapped(team, caller, answer).await
}

/// What a tool shared by an account's own tools and a 監工's answers, before its news.
pub(in crate::team) async fn answer(
    team: &Arc<Team>,
    caller: &Caller,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    match name {
        "helpers" => listing::helpers(team, caller).await,
        "create_tasks" => orders::create(team, caller, arguments).await,
        "delegate" => orders::delegate(team, caller, arguments).await,
        "list_tasks" => read::list(team, caller, arguments).await,
        "get_task" => read::get(team, caller, arguments).await,
        "history" => read::history(team, caller, arguments).await,
        "update_task" => orders::update(team, caller, arguments).await,
        "move_task" => orders::move_task(team, caller, arguments).await,
        "accept" => review::accept(team, caller, arguments).await,
        "send_back" => review::send_back(team, caller, arguments).await,
        "retry" => review::retry(team, caller, arguments).await,
        "answer" => review::answer_question(team, caller, arguments).await,
        "reassign" => orders::reassign(team, caller, arguments).await,
        "factory" => read::factory(team, caller, arguments).await,
        "wait" => match parse::<WaitArguments>(arguments) {
            Ok(arguments) => wait(team, caller, arguments).await,
            Err(error) => Err(error),
        },
        "pause" | "cancel" => match parse::<JobArguments>(arguments) {
            Ok(arguments) => act(team, caller, name, &arguments.job, None).await,
            Err(error) => Err(error),
        },
        "resume" => match parse::<MessageArguments>(arguments) {
            Ok(arguments) => act(team, caller, name, &arguments.job, arguments.message).await,
            Err(error) => Err(error),
        },
        "reply" => match parse::<MessageArguments>(arguments) {
            Ok(MessageArguments {
                job,
                message: Some(message),
            }) => act(team, caller, name, &job, Some(message)).await,
            Ok(_) => Err("reply needs a message".into()),
            Err(error) => Err(error),
        },
        super::notify::leader::NAME => match parse::<super::notify::leader::Arguments>(arguments) {
            Ok(arguments) => message_task(team, caller, arguments).await,
            Err(error) => Err(error),
        },
        _ => Err(no_tool(name)),
    }
}

pub(in crate::team) fn no_tool(name: &str) -> String {
    format!("there is no tool named {}", super::stream::clean(name, 60))
}

/// The `tools/call` answer: what waits for the caller's conversation goes along.
pub(in crate::team) async fn wrapped(
    team: &Arc<Team>,
    caller: &Caller,
    answer: Result<Value, String>,
) -> Value {
    let (body, is_error) = match answer {
        Ok(mut body) => {
            news::hand_over(team, caller, &mut body).await;
            (body, false)
        }
        Err(error) => (json!({"error": error}), true),
    };
    json!({
        "content": [{"type": "text", "text": body.to_string()}],
        "isError": is_error,
    })
}

async fn wait(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: WaitArguments,
) -> Result<Value, String> {
    caller.admitted(team).await?;
    let goal_session = caller.lead.as_ref().map(|lead| lead.session.as_str());
    let ids = match arguments.jobs {
        Some(names) => {
            if names.len() > 64 {
                return Err("list at most 64 tasks".into());
            }
            names
                .iter()
                .map(|name| view::find(team, caller, name))
                .collect::<Result<Vec<_>, _>>()?
        }
        // A 監工 waits for what its own goal handed out.
        None => team.board().ids(|job| {
            caller.queue.holds(job)
                && is_active(job.state)
                && goal_session.is_none_or(|session| job.conversation.as_deref() == Some(session))
        }),
    };
    for id in &ids {
        team.adopt_for_caller(id, caller).await;
    }
    // Only what is this conversation's to hear: another one's news stays for it.
    let conversation = conversation_of(team, caller).await;
    let heard: Vec<String> = ids
        .iter()
        .filter(|id| team.may_take(id, conversation.as_deref()))
        .cloned()
        .collect();
    team.wait(&ids, &heard, limits::wait(arguments.wait_ms))
        .await;
    let names = Names::of(team, caller).await;
    let mut jobs = Vec::new();
    let mut missing = Vec::new();
    for id in &ids {
        match view::snapshot(team, id, &names, true).await {
            Some(snapshot) => {
                // What it just read need not come again as a notification.
                if heard.contains(id)
                    && team
                        .board()
                        .get(id)
                        .is_some_and(|entry| board::is_settled(entry.job.state))
                {
                    team.learned(id).await;
                }
                jobs.push(snapshot);
            }
            // Deleted by the user while waiting.
            None => missing.push(names.get(id)),
        }
    }
    let messages = team.helper_messages(&heard).await;
    let mut answer = json!({"jobs": jobs});
    if !messages.is_empty() {
        team.notified(messages.iter().map(|message| message.id).collect())
            .await;
        news::add_messages(&mut answer, &names, &messages, jiff::Timestamp::now());
    }
    if !missing.is_empty() {
        answer["notFound"] = json!(missing);
    }
    Ok(answer)
}

async fn act(
    team: &Arc<Team>,
    caller: &Caller,
    tool: &str,
    name: &str,
    message: Option<String>,
) -> Result<Value, String> {
    caller.admitted(team).await?;
    let id = view::find(team, caller, name)?;
    team.adopt_for_caller(&id, caller).await;
    if let Some(message) = &message {
        limits::message(message, "message")?;
    }
    if matches!(tool, "resume" | "reply") {
        // Making a helper work again is handing it a task.
        caller.admitted_to_hand(team).await?;
    }
    let done = match tool {
        "pause" => team.pause(&id).await,
        "cancel" => team.cancel(&id, cm_proto::TeamSpeaker::Leader).await,
        "resume" => team.resume(&id, message).await,
        _ => match message {
            Some(message) => team.reply(&id, message).await,
            None => return Err("reply needs a message".into()),
        },
    };
    refusal(done, name)?;
    let names = Names::of(team, caller).await;
    view::snapshot(team, &id, &names, false)
        .await
        .ok_or_else(|| format!("there is no task {name}"))
}

/// What the main account reads when a task cannot do what it asked.
pub(in crate::team) fn refusal<T>(done: Result<T, Refusal>, name: &str) -> Result<T, String> {
    done.map_err(|refusal| match refusal {
        Refusal::Unknown => format!("there is no task {}", super::stream::clean(name, 20)),
        Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => reason,
    })
}

async fn message_task(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: super::notify::leader::Arguments,
) -> Result<Value, String> {
    caller.admitted(team).await?;
    let id = view::find(team, caller, arguments.job())?;
    team.adopt_for_caller(&id, caller).await;
    super::notify::leader::message_task(team, caller, arguments.with_job(id)).await
}

/// The conversation the caller is in: a 監工's goal session, else what its Linux says.
pub(in crate::team) async fn conversation_of(team: &Team, caller: &Caller) -> Option<String> {
    match &caller.lead {
        Some(lead) => Some(lead.session.clone()),
        None => team
            .caller_conversation(caller, false)
            .await
            .map(|found| found.session),
    }
}
