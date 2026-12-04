//! A member's tools: `ask`, `report`, `note`.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewOutcome, CrewQuestion, CrewQuestionTo, CrewSpeaker, CrewTaskState,
    MAX_CREW_MESSAGE_BYTES, MAX_CREW_REPORT_CHARS,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{invalid_arguments, unknown_tool};
use crate::crew::Crew;
use crate::crew::board::Reported;
use crate::crew::board::state::Event;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::persist::task_not_found;

const MAX_SUMMARY_CHARS: usize = 400;
const MAX_NOTE_CHARS: usize = 300;
const MAX_OPTIONS: usize = 6;
const MAX_FILES: usize = 100;
/// Between a report's words and the files it named, for 監工.
const FILES: &str = "\n\nFiles:\n";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    question: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    to: Option<CrewQuestionTo>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    outcome: CrewOutcome,
    summary: String,
    #[serde(default)]
    report: Option<String>,
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    text: String,
}

pub(super) async fn call(
    crew: &Arc<Crew>,
    task: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let answered = match name {
        "ask" => {
            let ask: Ask =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            let to = ask.to.unwrap_or(CrewQuestionTo::Lead);
            crew.take_question(task, &ask.question, ask.options, to)
                .await
        }
        "report" => {
            let report: Report =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            let text = whole(&report);
            crew.take_report(task, report.outcome, Some(report.summary), &text)
                .await
        }
        "note" => {
            let note: Note =
                serde_json::from_value(arguments).map_err(|error| invalid_arguments(&error))?;
            crew.take_note(task, &note.text).await
        }
        _ => return Err(unknown_tool(name)),
    };
    answered.map_err(|error| error.message)
}

/// The report as kept: its own text, else its summary, and the files it named.
fn whole(report: &Report) -> String {
    let mut text = report
        .report
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(&report.summary)
        .to_owned();
    let files: Vec<String> = report
        .files
        .iter()
        .take(MAX_FILES)
        .map(|file| format!("- {}", crate::team::stream::clean(file, 300)))
        .collect();
    if !files.is_empty() {
        text.push_str(FILES);
        text.push_str(&files.join("\n"));
    }
    text
}

/// A report as the person reads it: the files it named, without 監工's heading over them.
pub(crate) fn for_person(report: String) -> String {
    let Some((text, files)) = report.rsplit_once(FILES) else {
        return report;
    };
    if files.is_empty() || !files.lines().all(|file| file.starts_with("- ")) {
        return report;
    }
    format!("{text}\n\n{files}")
}

impl Crew {
    /// The member asks; the task waits for the answer.
    pub(in crate::crew) async fn take_question(
        self: &Arc<Self>,
        id: &str,
        question: &str,
        options: Vec<String>,
        to: CrewQuestionTo,
    ) -> Result<Value, ApiError> {
        let text = validate::text("question", question, MAX_CREW_MESSAGE_BYTES)?;
        if text.is_empty() {
            return Err(invalid("question", "empty", "the question is empty"));
        }
        if options.len() > MAX_OPTIONS {
            return Err(invalid(
                "options",
                "too_many",
                format!("at most {MAX_OPTIONS} options"),
            ));
        }
        let options = options
            .iter()
            .map(|option| validate::line("options", option, 200))
            .collect::<Result<Vec<_>, _>>()?;
        let asked = CrewQuestion {
            id: crate::team::live::token("q"),
            text: text.clone(),
            options,
            to,
            at: Timestamp::now(),
        };
        self.apply_with(id, Event::Ask(asked), |task| {
            task.live.reported = None;
            task.live.is_held_open = false;
        })
        .await?;
        self.note(
            id,
            CrewEventKind::Asked,
            Some(CrewSpeaker::Member),
            Some(text),
        )
        .await;
        self.tell_asked(id).await;
        self.kick();
        Ok(json!({
            "asked": true,
            "next": "End your turn now. The answer is your next message.",
        }))
    }

    /// The member reports; the task settles once nothing unread is left for it.
    pub(in crate::crew) async fn take_report(
        self: &Arc<Self>,
        id: &str,
        outcome: CrewOutcome,
        summary: Option<String>,
        report: &str,
    ) -> Result<Value, ApiError> {
        let report = bounded(report);
        if report.trim().is_empty() {
            return Err(invalid("summary", "empty", "say what you did"));
        }
        let summary = summary.unwrap_or_else(|| report.clone());
        let short = crate::team::stream::clean(&summary, MAX_SUMMARY_CHARS);
        let waits = self
            .edit(id, |task| {
                if !matches!(
                    task.state,
                    CrewTaskState::Working | CrewTaskState::Asking | CrewTaskState::Done
                ) {
                    return None;
                }
                task.summary = Some(short.clone());
                task.live.is_nudged = false;
                let waits = task.blocks_settling();
                if waits {
                    task.live.reported = Some(Reported {
                        outcome,
                        is_news: true,
                    });
                }
                Some(waits)
            })
            .ok_or_else(|| task_not_found(id))?
            .ok_or_else(|| {
                ApiError::invalid_request("the task does not work now")
                    .with_param("reason", "not_now")
            })?;
        let (task, kept) = (id.to_owned(), report);
        self.store
            .call(move |store| store.set_crew_task_report(&task, &kept))
            .await?;
        self.note(
            id,
            CrewEventKind::Reported,
            Some(CrewSpeaker::Member),
            Some(short),
        )
        .await;
        if waits {
            self.keep(id).await;
            return Ok(json!({
                "received": true,
                "next": "There are messages for you that you have not read: end your turn now, \
                    and they come as your next one. Report again only if they change anything.",
            }));
        }
        self.settle(id, outcome, true).await;
        Ok(json!({"received": true, "next": "End your turn now."}))
    }

    async fn take_note(self: &Arc<Self>, id: &str, text: &str) -> Result<Value, ApiError> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = crate::team::stream::clean(&text, MAX_NOTE_CHARS);
        if text.is_empty() {
            return Err(invalid("text", "empty", "the note is empty"));
        }
        self.edit(id, |task| task.summary = Some(text.clone()))
            .ok_or_else(|| task_not_found(id))?;
        self.note(
            id,
            CrewEventKind::Note,
            Some(CrewSpeaker::Member),
            Some(text),
        )
        .await;
        self.keep(id).await;
        Ok(json!({"noted": true, "next": "Go on."}))
    }
}

/// The report kept: its start and its end when it is too long.
fn bounded(report: &str) -> String {
    let report = report.replace('\0', "");
    let count = report.chars().count();
    if count <= MAX_CREW_REPORT_CHARS {
        return report;
    }
    let marker = format!(
        "\n\n[… {} characters left out …]\n\n",
        count - MAX_CREW_REPORT_CHARS
    );
    let room = MAX_CREW_REPORT_CHARS - marker.chars().count() - 8;
    let head = room * 2 / 3;
    let tail = room - head;
    let mut cut: String = report.chars().take(head).collect();
    cut.push_str(&marker);
    cut.extend(report.chars().skip(count - tail));
    cut
}

pub(super) fn definitions() -> Value {
    json!([
        {
            "name": "report",
            "description": "Reports that the task is done, or cannot be done. Call it once, at the end; then end your turn. summary: one or two sentences. report: the whole report in Markdown, at most 30,000 characters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "outcome": {"type": "string", "enum": ["succeeded", "failed"]},
                    "summary": {"type": "string"},
                    "report": {"type": "string"},
                    "files": {"type": "array", "items": {"type": "string"}, "description": "Files that matter for whoever reads it."},
                },
                "required": ["outcome", "summary"],
                "additionalProperties": false,
            },
        },
        {
            "name": "ask",
            "description": "Asks instead of guessing, when you lack a decision or material. Then end your turn: the answer is your next message. to: lead (the default), or you (the person, for what only a person can decide or give).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": {"type": "string"},
                    "options": {"type": "array", "items": {"type": "string"}, "maxItems": MAX_OPTIONS},
                    "to": {"type": "string", "enum": ["lead", "you"]},
                },
                "required": ["question"],
                "additionalProperties": false,
            },
        },
        {
            "name": "note",
            "description": "One line on where you are, for the people watching. It wakes nobody.",
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
                "additionalProperties": false,
            },
        },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_report_keeps_its_start_and_end() {
        let long = format!("start{}end", "x".repeat(MAX_CREW_REPORT_CHARS));
        let kept = bounded(&long);
        assert!(kept.chars().count() <= MAX_CREW_REPORT_CHARS);
        assert!(kept.starts_with("start") && kept.ends_with("end"));
        assert_eq!(bounded("short"), "short");
    }
}
