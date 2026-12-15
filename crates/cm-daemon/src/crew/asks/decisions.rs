//! What the person decided of a project's questions and reports' lines (`crew.decisions`), and
//! what of it a lead reads with `ask_user{past}`.

use cm_proto::{
    ApiError, CrewAskKind, CrewDecision, CrewDecisionPage, CrewDecisionsQuery, CrewSpeaker,
    MAX_CREW_DECISION_PAGE,
};
use cm_store::{CrewAskRecord, CrewDecisionFilter};
use jiff::Timestamp;

use super::Body;
use crate::crew::Crew;
use crate::crew::board::record::{from_json, from_word};
use crate::crew::directory::validate::invalid;
use crate::crew::goals::goal_not_found;

/// A page when the app does not say.
const DEFAULT_PAGE: u32 = 50;
/// What a lead reads at once.
const PAST: usize = 20;
/// Longest words to look for, in characters.
const MAX_WORDS_CHARS: usize = 200;

impl Crew {
    /// `crew.decisions`.
    pub(crate) async fn decisions(
        &self,
        query: CrewDecisionsQuery,
    ) -> Result<CrewDecisionPage, ApiError> {
        self.project(&query.project)?;
        if let Some(goal) = &query.goal {
            let state = self.state();
            if state
                .goals
                .get(goal)
                .is_none_or(|found| found.project != query.project)
            {
                return Err(goal_not_found(goal));
            }
        }
        let before = query.after.as_deref().map(cursor).transpose()?;
        let limit = query
            .limit
            .unwrap_or(DEFAULT_PAGE)
            .clamp(1, MAX_CREW_DECISION_PAGE);
        let filter = CrewDecisionFilter {
            project: query.project,
            goal: query.goal,
            text: words("text", query.text.as_deref())?,
            before,
            limit,
        };
        let (decisions, next) = self.read_decisions(filter).await?;
        Ok(CrewDecisionPage { decisions, next })
    }

    /// The latest decisions of the goal's project with `text` in them, any when it is blank;
    /// whether there are more.
    pub(in crate::crew) async fn past_decisions(
        &self,
        goal: &str,
        text: &str,
    ) -> Result<(Vec<CrewDecision>, bool), ApiError> {
        let project = self
            .state()
            .goals
            .get(goal)
            .map(|found| found.project.clone())
            .ok_or_else(|| goal_not_found(goal))?;
        let filter = CrewDecisionFilter {
            project,
            goal: None,
            text: words("past", Some(text))?,
            before: None,
            limit: u32::try_from(PAST + 1).unwrap_or(u32::MAX),
        };
        let (mut decisions, next) = self.read_decisions(filter).await?;
        decisions.truncate(PAST);
        Ok((decisions, next.is_some()))
    }

    /// The decisions `filter` finds, and the page after when it found as many as it may.
    async fn read_decisions(
        &self,
        filter: CrewDecisionFilter,
    ) -> Result<(Vec<CrewDecision>, Option<String>), ApiError> {
        let limit = filter.limit as usize;
        let records = self
            .store
            .call(move |store| store.crew_decisions(&filter))
            .await?;
        let next = records
            .last()
            .filter(|_| records.len() == limit)
            .and_then(|last| Some(cursor_at(last.answered_at?, &last.id)));
        let state = self.state();
        let decisions = records
            .into_iter()
            .filter_map(|record| {
                let title = state
                    .goals
                    .get(&record.goal)
                    .map(|goal| goal.title.clone())
                    .unwrap_or_default();
                decision(record, title)
            })
            .collect();
        Ok((decisions, next))
    }
}

fn decision(record: CrewAskRecord, title: String) -> Option<CrewDecision> {
    let kind = from_word::<CrewAskKind>(&record.kind)?;
    let body = from_json::<Body>(&record.body)?;
    let by = match record.answered_by.as_deref()? {
        "user" => CrewSpeaker::You,
        "lead" => CrewSpeaker::Lead,
        "plugin" => CrewSpeaker::Plugin,
        _ => return None,
    };
    let plugin = record
        .plugin
        .as_deref()
        .filter(|_| by == CrewSpeaker::Plugin)
        .and_then(from_json);
    let answer = record.answer.filter(|_| record.state == "answered");
    Some(CrewDecision {
        id: record.id,
        goal: record.goal,
        title,
        task: record.task,
        kind,
        text: body.text,
        options: body.options,
        recommended: body.recommended,
        urgency: body.urgency,
        due: body.due,
        answer,
        by,
        plugin,
        asked_at: record.created_at,
        at: record.answered_at?,
    })
}

/// Where a page that ends with `decision` goes on: for a phone given fewer than a page holds.
pub(crate) fn cursor_after(decision: &CrewDecision) -> String {
    cursor_at(decision.at, &decision.id)
}

fn cursor_at(at: Timestamp, id: &str) -> String {
    format!("{}:{id}", at.as_millisecond())
}

/// `<milliseconds>:<id>` of the last decision of the page before.
fn cursor(after: &str) -> Result<(Timestamp, String), ApiError> {
    let wrong = || invalid("after", "invalid", "after is the next of the page before");
    let (at, id) = after.split_once(':').ok_or_else(wrong)?;
    let at = at
        .parse::<i64>()
        .ok()
        .and_then(|at| Timestamp::from_millisecond(at).ok())
        .ok_or_else(wrong)?;
    if id.is_empty() {
        return Err(wrong());
    }
    Ok((at, id.to_owned()))
}

fn words(field: &str, text: Option<&str>) -> Result<Option<String>, ApiError> {
    let text = text.map(str::trim).filter(|text| !text.is_empty());
    if text.is_some_and(|text| text.chars().count() > MAX_WORDS_CHARS) {
        return Err(invalid(
            field,
            "too_long",
            format!("{field} is at most {MAX_WORDS_CHARS} characters"),
        ));
    }
    Ok(text.map(str::to_owned))
}
