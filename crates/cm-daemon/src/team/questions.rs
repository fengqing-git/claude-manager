//! Typed questions (`docs/delegation.md`〈工單〉): a worker missing material or a decision
//! asks with the `ask` tool of its `task` server instead of guessing. Its run pauses when the
//! step ends, freeing its slot, and the task waits in `waiting_answer`. The person answers in
//! the app (`team.answer`); a question for the main account reaches its conversation like a
//! helper's message and is answered with the `answer` tool. The answer goes back to the same
//! worker conversation: the task waits again at the head of its priority. A question for the
//! person never wakes the main account.

use std::time::Duration;

use cm_proto::{
    AnswerTeamQuestion, ApiError, MAX_ANSWER_BYTES, MAX_EVIDENCE_BYTES, MAX_OPTION_CHARS,
    MAX_QUESTION_BYTES, MAX_QUESTION_OPTIONS, MIN_QUESTION_OPTIONS, TeamAnswer, TeamHistoryEntry,
    TeamJob, TeamJobItem, TeamJobState, TeamNotificationKind, TeamQuestion, TeamQuestionKind,
    TeamQuestionTo, TeamSpeaker,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::Team;
use super::board::Wish;
use super::jobs::{Refusal, refused};
use super::live::token;
use crate::daemon::Daemon;

/// How long an answer waits for a run that asked to finish pausing.
const SETTLING: Duration = Duration::from_secs(90);

/// What the worker's `ask` tool takes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::team) struct Ask {
    question: String,
    #[serde(default)]
    options: Vec<String>,
    to: TeamQuestionTo,
    kind: TeamQuestionKind,
    evidence: Option<String>,
}

impl Ask {
    /// The question, checked: sizes, and 2 to 6 short options when there are any.
    fn checked(self) -> Result<TeamQuestion, String> {
        let question =
            text(&self.question, "question", MAX_QUESTION_BYTES)?.ok_or("the question is empty")?;
        let evidence = match &self.evidence {
            Some(evidence) => text(evidence, "evidence", MAX_EVIDENCE_BYTES)?,
            None => None,
        };
        if !self.options.is_empty()
            && !(MIN_QUESTION_OPTIONS..=MAX_QUESTION_OPTIONS).contains(&self.options.len())
        {
            return Err(format!(
                "give {MIN_QUESTION_OPTIONS} to {MAX_QUESTION_OPTIONS} options, or none"
            ));
        }
        let mut options = Vec::with_capacity(self.options.len());
        for option in &self.options {
            let option = option.trim();
            if option.is_empty()
                || option.chars().count() > MAX_OPTION_CHARS
                || option.chars().any(char::is_control)
            {
                return Err(format!(
                    "each option is one line of at most {MAX_OPTION_CHARS} characters"
                ));
            }
            if options.iter().any(|known: &String| known == option) {
                return Err("the options repeat".into());
            }
            options.push(option.to_owned());
        }
        Ok(TeamQuestion {
            id: token("q"),
            to: self.to,
            kind: self.kind,
            question,
            options,
            evidence,
            asked_at: Timestamp::now(),
        })
    }
}

/// Text of at most `limit` bytes, trimmed; `None` when blank.
fn text(text: &str, what: &str, limit: usize) -> Result<Option<String>, String> {
    if text.len() > limit {
        return Err(format!("the {what} is longer than {} KiB", limit / 1024));
    }
    if text.contains('\0') {
        return Err(format!("the {what} contains a NUL character"));
    }
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

impl Team {
    /// The worker of `job` asks. The question is kept in the task's history and on the task;
    /// one for the main account also reaches its conversation; the run pauses when its step
    /// ends, and the task then waits for the answer.
    pub(in crate::team) async fn ask_question(&self, job: &str, ask: Ask) -> Result<Value, String> {
        let question = ask.checked()?;
        let view = {
            let mut board = self.board();
            let entry = board.get_mut(job).ok_or("the task is not running")?;
            if entry.job.question.is_some() {
                return Err(
                    "your earlier question is still open; stop and wait for its answer".into(),
                );
            }
            let wish = entry.wish.as_ref().ok_or("the task is not running")?;
            if entry.job.state == TeamJobState::Working {
                wish.send_replace(Wish::Pause);
                entry.job.state = TeamJobState::Pausing;
            }
            entry.job.question = Some(question.clone());
            entry.job.updated_at = Timestamp::now();
            self.view(entry)
        };
        self.publish(view);
        self.add_history(
            job,
            TeamHistoryEntry::Question {
                question: question.clone(),
            },
        )
        .await;
        let shown = shown(&question);
        self.record(
            job,
            [TeamJobItem::Message {
                from: TeamSpeaker::Helper,
                text: shown.clone(),
                images: Vec::new(),
                id: None,
            }],
        );
        self.flush_live(job).await;
        if question.to == TeamQuestionTo::Main {
            // The task's id is in the update's own line and facts: none in words the person
            // reads.
            let text = format!("{shown}\nAnswer it with the answer tool for this task.");
            self.notify(job, TeamNotificationKind::Message, &text).await;
        }
        self.add_job_activity(
            job,
            cm_proto::TeamActivityWhat::Asked {
                question: super::roles::activity::member_line(&question.question),
                to_user: question.to == TeamQuestionTo::Owner,
            },
        )
        .await;
        tracing::info!(job, to = ?question.to, kind = ?question.kind, "a helper asked a question");
        Ok(json!({
            "asked": true,
            "note": "Your question is recorded and this run stops when this step ends. Do not guess or work around it: end your turn now. The answer comes as your next message, starting with [Answer to your question].",
        }))
    }

    /// Answers the open question of `id` (the one named by `question`, when given): the same
    /// worker goes on with the answer, at the head of its priority. A run that asked and is
    /// still stopping is waited for a moment.
    pub(in crate::team) async fn answer_question(
        &self,
        id: &str,
        question: Option<&str>,
        answer: &str,
        by: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        let answer = text(answer, "answer", MAX_ANSWER_BYTES)
            .map_err(|error| refused(&error))?
            .ok_or_else(|| refused("the answer is empty"))?;
        self.settled_question(id).await?;
        let priority = {
            let board = self.board();
            board.get(id).ok_or(Refusal::Unknown)?.job.priority
        };
        let head = self.head_rank(id, priority);
        let asked = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            let open = entry
                .job
                .question
                .clone()
                .filter(|_| entry.job.state == TeamJobState::WaitingAnswer)
                .ok_or_else(|| refused("the task has no open question"))?;
            if question.is_some_and(|wanted| wanted != open.id) {
                return Err(refused("that question was answered already"));
            }
            if by == TeamSpeaker::Leader && open.to == TeamQuestionTo::Owner {
                return Err(refused(
                    "this question is for the user, who answers it in Claude Manager",
                ));
            }
            let message = format!("{}\n{answer}", heading(by));
            entry.pending = Some(match entry.pending.take() {
                Some(pending) => format!("{pending}\n\n{message}"),
                None => message,
            });
            entry.job.question = None;
            entry.job.state = TeamJobState::Queued;
            entry.job.rank = head;
            entry.note = None;
            entry.job.updated_at = Timestamp::now();
            open
        };
        self.save(id).await;
        let job = self.job(id).ok_or(Refusal::Unknown)?;
        self.publish(job.clone());
        self.add_history(
            id,
            TeamHistoryEntry::Answer(TeamAnswer {
                question: asked.id,
                by,
                text: answer.clone(),
                at: Timestamp::now(),
            }),
        )
        .await;
        self.record(
            id,
            [TeamJobItem::Message {
                from: by,
                text: answer,
                images: Vec::new(),
                id: None,
            }],
        );
        self.flush_live(id).await;
        tracing::info!(job = id, by = ?by, "a question was answered");
        self.kick();
        Ok(job)
    }

    /// Waits while the run that asked is stopping; refuses when there is nothing to answer.
    async fn settled_question(&self, id: &str) -> Result<(), Refusal> {
        let mut changes = self.changes.subscribe();
        let deadline = Instant::now() + SETTLING;
        loop {
            changes.borrow_and_update();
            let is_stopping = {
                let board = self.board();
                let entry = board.get(id).ok_or(Refusal::Unknown)?;
                entry.job.question.is_some()
                    && matches!(
                        entry.job.state,
                        TeamJobState::Working | TeamJobState::Pausing
                    )
            };
            if !is_stopping {
                return Ok(());
            }
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return Ok(()) },
                () = tokio::time::sleep_until(deadline) => {
                    return Err(refused("the task is still stopping after its question; try again shortly"));
                }
            }
        }
    }

    /// The state a run that ended leaves the task in, given its question: one that asked
    /// waits for the answer; one cancelled or unable to go on forgets the question.
    pub(in crate::team) fn settle_question(&self, id: &str, state: TeamJobState) -> TeamJobState {
        let mut board = self.board();
        let Some(entry) = board.get_mut(id) else {
            return state;
        };
        if entry.job.question.is_none() {
            return state;
        }
        let waits = !matches!(state, TeamJobState::Cancelled) && entry.can_continue();
        if waits {
            TeamJobState::WaitingAnswer
        } else {
            entry.job.question = None;
            state
        }
    }

    /// Puts back the open questions of tasks that waited for an answer when the daemon
    /// stopped; a task whose question cannot be read is paused, so it can still go on.
    pub(in crate::team) async fn restore_questions(&self) {
        let waiting: Vec<String> = self
            .board()
            .ids(|job| job.state == TeamJobState::WaitingAnswer);
        for id in waiting {
            let open = self.history(&id).await.and_then(|history| {
                let mut open = None;
                for entry in history.entries {
                    match entry {
                        TeamHistoryEntry::Question { question } => open = Some(question),
                        TeamHistoryEntry::Answer(_) => open = None,
                        _ => {}
                    }
                }
                open
            });
            let is_open = open.is_some();
            self.change(&id, !is_open, |entry| match open {
                Some(question) => entry.job.question = Some(question),
                None => entry.job.state = TeamJobState::Paused,
            })
            .await;
        }
    }
}

/// The question as the transcript and the main account's conversation show it.
fn shown(question: &TeamQuestion) -> String {
    let whom = match question.to {
        TeamQuestionTo::Owner => "the user",
        TeamQuestionTo::Main => "you",
    };
    let about = match question.kind {
        TeamQuestionKind::Material => "material",
        TeamQuestionKind::Decision => "decision",
        TeamQuestionKind::Review => "review",
    };
    let mut text = format!("Question for {whom} ({about}): {}", question.question);
    for (at, option) in question.options.iter().enumerate() {
        text.push_str(&format!("\n{}. {option}", at + 1));
    }
    if let Some(evidence) = &question.evidence {
        text.push_str(&format!("\nEvidence: {evidence}"));
    }
    text
}

/// What the worker's next message starts with.
fn heading(by: TeamSpeaker) -> &'static str {
    match by {
        TeamSpeaker::Leader => "[Answer to your question, from the main account]",
        TeamSpeaker::User | TeamSpeaker::Helper | TeamSpeaker::Check | TeamSpeaker::Reviewer => {
            "[Answer to your question, from the user]"
        }
    }
}

/// `team.answer`: the person answers in the app.
pub(crate) async fn answer(
    daemon: &Daemon,
    params: AnswerTeamQuestion,
) -> Result<TeamJob, ApiError> {
    super::handlers::answer(
        &params.job,
        daemon
            .team
            .answer_question(
                &params.job,
                Some(&params.question),
                &params.answer,
                TeamSpeaker::User,
            )
            .await,
    )
}

#[cfg(test)]
#[path = "questions_tests.rs"]
mod tests;
