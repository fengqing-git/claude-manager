//! `message_task`: the main account's Claude writes to one of its tasks, the way the user does
//! from the task's box: read while the helper works when it can, otherwise when its run ends,
//! or as its next run when it is not working.

use std::sync::Arc;

use cm_proto::{TeamDeliveryState, TeamSpeaker, TeamSteerWhen};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::team::Team;
use crate::team::delegate::Caller;

pub(in crate::team) const NAME: &str = "message_task";

pub(in crate::team) fn definition() -> Value {
    json!({
        "name": NAME,
        "description": "Sends a message to one of your tasks' helpers, like writing to a running subagent: a helper that reads messages while it works gets it at its next step; any other (Codex, for one) gets it only after its current step, when its run ends, and if that run finishes the task the message waits for your next reply instead of starting the helper again; a task that is not running continues with it (as reply or resume would). Use it to answer a helper's message, add instructions, or assign more work in the same branch. Returns at once.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "job": {"type": "string", "description": "The task's id, such as T-0042 (or its short id, such as t7k2a)."},
                "text": {"type": "string", "description": "The message, at most 32 KiB."},
            },
            "required": ["job", "text"],
            "additionalProperties": false,
        },
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct Arguments {
    job: String,
    text: String,
}

impl Arguments {
    pub(in crate::team) fn job(&self) -> &str {
        &self.job
    }

    /// The same message, for the task by its short id.
    pub(in crate::team) fn with_job(self, job: String) -> Self {
        Self { job, ..self }
    }
}

pub(in crate::team) async fn message_task(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Arguments,
) -> Result<Value, String> {
    let Arguments { job, text } = arguments;
    let is_running = team
        .board()
        .get(&job)
        .is_some_and(|entry| entry.wish.is_some());
    if !is_running {
        // Making a helper work again is handing it a task.
        caller.admitted_to_hand(team).await?;
    }
    let sent = team
        .send_to_helper(
            &job,
            text,
            Vec::new(),
            TeamSteerWhen::Now,
            TeamSpeaker::Leader,
        )
        .await
        .map_err(|error| error.message)?;
    let reads_now = is_running && team.input_of(&job).await.is_live;
    let delivery = match (is_running, reads_now) {
        (true, true) => "the helper reads it at its next step",
        (true, false) => {
            "the helper cannot read messages while it works: it gets this after its current step, when its run ends; if that run finishes the task, the message waits and goes with your next reply or fix"
        }
        (false, _) => "the task continues with it now",
    };
    Ok(json!({
        "job": job,
        "message": sent.id,
        "state": match sent.state {
            TeamDeliveryState::Queued => "queued",
            TeamDeliveryState::Sent => "sent",
            TeamDeliveryState::Delivered => "delivered",
            TeamDeliveryState::Failed => "failed",
        },
        "delivery": delivery,
    }))
}
