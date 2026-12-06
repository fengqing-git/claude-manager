//! Approving or refusing the command a member asked to run: `crew.approve`, and the lead's
//! `answer` with `approve`. Both show the whole command; no other words answer it.

use std::sync::Arc;

use cm_proto::{
    ApiError, ApproveCrewCommand, CrewQuestionKind, CrewQuestionTo, CrewSpeaker, CrewTask,
    MAX_CREW_MESSAGE_BYTES,
};
use cm_store::CrewAskRecord;
use jiff::Timestamp;
use serde_json::json;

use super::notice;
use crate::crew::Crew;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::messages::answered_already;
use crate::crew::persist::task_not_found;

impl Crew {
    /// Whether a decision on question `read` counts for the task's open question `open`: that
    /// one, or one that asks again for the same command, which nobody answered meanwhile.
    pub(in crate::crew) fn counts_for(&self, task: &str, read: &str, open: &str) -> bool {
        read == open
            || self.edit(task, |task| {
                task.asked_again(read)
                    .is_some_and(|question| question.id == open)
            }) == Some(true)
    }

    pub(in crate::crew) async fn approve(
        self: &Arc<Self>,
        params: ApproveCrewCommand,
        by: CrewSpeaker,
    ) -> Result<CrewTask, ApiError> {
        let answered_by = match by {
            CrewSpeaker::You => "user",
            CrewSpeaker::Lead => "lead",
            CrewSpeaker::Member => {
                return Err(invalid(
                    "task",
                    "needs_person",
                    "a member cannot approve a command",
                ));
            }
        };
        let note = params
            .note
            .as_deref()
            .map(|note| validate::text("note", note, MAX_CREW_MESSAGE_BYTES))
            .transpose()?
            .filter(|note| !note.is_empty());
        let (goal, question) = {
            let state = self.state();
            let task = state
                .tasks
                .get(&params.task)
                .ok_or_else(|| task_not_found(&params.task))?;
            let question = task
                .open_question(&params.question)
                .cloned()
                .ok_or_else(answered_already)?;
            (task.goal.clone(), question)
        };
        let command = question
            .command
            .clone()
            .filter(|_| question.kind == Some(CrewQuestionKind::Command))
            .ok_or_else(|| {
                invalid(
                    "question",
                    "not_a_command",
                    "that question asks to run no command: answer it",
                )
            })?;
        // One the member put to the person is theirs alone to allow.
        if params.approve && by != CrewSpeaker::You && question.to == CrewQuestionTo::You {
            return Err(invalid(
                "question",
                "needs_person",
                "that command was put to the user: only they can approve it. Leave it to them, \
                 or deny it",
            ));
        }
        let text = notice::decision(&command, by, params.approve, note.as_deref());
        let words = match &note {
            Some(note) => format!("{command}\n{note}"),
            None => command.clone(),
        };
        let sent = self
            .answer_command(&params.task, by, question.id, &text, params.approve, words)
            .await?;
        let record = CrewAskRecord {
            id: crate::team::live::token("k"),
            goal,
            task: Some(params.task),
            kind: "command".to_owned(),
            body: json!({"command": command, "note": note}).to_string(),
            state: "answered".to_owned(),
            answer: Some(if params.approve { "approved" } else { "denied" }.to_owned()),
            answered_by: Some(answered_by.to_owned()),
            created_at: question.at,
            answered_at: Some(Timestamp::now()),
        };
        let kept = self
            .store
            .call(move |store| store.add_crew_ask(&record))
            .await;
        if let Err(error) = kept {
            tracing::warn!(code = %error.code, "could not keep how a command was decided");
        }
        Ok(sent.task)
    }
}
