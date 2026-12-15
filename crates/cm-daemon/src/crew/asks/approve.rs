//! Approving or refusing the command a member asked to run: `crew.approve`, and the lead's
//! `answer` with `approve`. Both show the whole command; no other words answer it. An approval
//! may hold for the same command until the task closes (`always`).

use std::sync::Arc;

use cm_proto::{
    ApiError, ApproveCrewCommand, CrewEventKind, CrewQuestionKind, CrewQuestionTo, CrewSpeaker,
    CrewTask, MAX_CREW_MESSAGE_BYTES,
};
use cm_store::CrewAskRecord;
use jiff::Timestamp;
use serde_json::json;

use super::notice;
use crate::crew::Crew;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::messages::{Decision, answered_already};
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
            CrewSpeaker::Plugin => {
                return Err(crate::crew::asker::only_the_persons("approves a command"));
            }
        };
        if params.always && !params.approve {
            return Err(invalid(
                "always",
                "needs_approval",
                "always goes with an approval: it approves the same command again",
            ));
        }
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
        // One the member put to the person is theirs alone to allow; so is one 駕駛員 passed on.
        let is_persons = question.to == CrewQuestionTo::You
            || question
                .passed_on
                .as_ref()
                .is_some_and(|passed| passed.advice.is_some());
        if params.approve && by != CrewSpeaker::You && is_persons {
            return Err(invalid(
                "question",
                "needs_person",
                "that command is the user's to decide now: only they can approve it. Leave it to \
                 them, or deny it",
            ));
        }
        let (text, decision) = match (params.approve, params.always) {
            (false, _) => (
                notice::decision(&command, by, false, note.as_deref()),
                Decision::Refused,
            ),
            (true, for_task) => (
                notice::approval(&command, by, for_task, note.as_deref()),
                Decision::Approved { for_task },
            ),
        };
        let words = match &note {
            Some(note) => format!("{command}\n{note}"),
            None => command.clone(),
        };
        let sent = self
            .answer_command(&params.task, by, question.id, &text, decision, words)
            .await?;
        let kept = Kept {
            goal,
            task: params.task,
            asked_at: question.at,
            by: answered_by,
            is_approved: params.approve,
        };
        self.keep_decision(
            kept,
            json!({"command": command, "note": note, "always": params.always}),
        )
        .await;
        Ok(sent.task)
    }

    /// A command approved until the task closes was asked again: approved at once, by whoever
    /// approved it, as its history and the record of decisions say.
    pub(in crate::crew) async fn approved_again(
        &self,
        id: &str,
        command: &str,
        by: CrewSpeaker,
    ) -> Result<String, ApiError> {
        let goal = self
            .edit(id, |task| task.goal.clone())
            .ok_or_else(|| task_not_found(id))?;
        let words = format!("{command}\n(approved before, for the rest of the task)");
        self.note(id, CrewEventKind::Approved, Some(by), Some(words))
            .await;
        let kept = Kept {
            goal,
            task: id.to_owned(),
            asked_at: Timestamp::now(),
            by: if by == CrewSpeaker::You {
                "user"
            } else {
                "lead"
            },
            is_approved: true,
        };
        self.keep_decision(kept, json!({"command": command, "again": true}))
            .await;
        Ok(notice::approved_again(command, by))
    }

    async fn keep_decision(&self, kept: Kept, body: serde_json::Value) {
        let record = CrewAskRecord {
            id: crate::team::live::token("k"),
            goal: kept.goal,
            task: Some(kept.task),
            kind: "command".to_owned(),
            body: body.to_string(),
            state: "answered".to_owned(),
            answer: Some(
                if kept.is_approved {
                    "approved"
                } else {
                    "denied"
                }
                .to_owned(),
            ),
            answered_by: Some(kept.by.to_owned()),
            created_at: kept.asked_at,
            answered_at: Some(Timestamp::now()),
            plugin: None,
        };
        let added = self
            .store
            .call(move |store| store.add_crew_ask(&record))
            .await;
        if let Err(error) = added {
            tracing::warn!(code = %error.code, "could not keep how a command was decided");
        }
    }
}

/// What the record of decisions keeps of one.
struct Kept {
    goal: String,
    task: String,
    asked_at: Timestamp,
    by: &'static str,
    is_approved: bool,
}
