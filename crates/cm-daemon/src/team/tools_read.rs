//! The tools that read work orders: the list, one task, its history and the factory.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_model::Language;
use cm_proto::{
    TeamAttempt, TeamAttemptCause, TeamHistoryEntry, TeamJob, TeamJobState, TeamSpeaker,
    TeamVerdict, TeamWorker,
};
use serde_json::{Value, json};

use super::args::{self, JobArguments, ListArguments, NoArguments, parse};
use super::schema::{DEFAULT_LISTED, MAX_LISTED};
use super::view::{self, Names};
use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::report;

/// How much of an earlier run's report `history` shows.
const EARLIER_REPORT_CHARS: usize = 1_500;
/// How many of the next tasks to start `factory` shows.
const NEXT_SHOWN: usize = 5;

pub(super) async fn list(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: ListArguments = parse(arguments)?;
    caller.admitted(team).await?;
    let states = arguments.states.as_deref().map(args::states).transpose()?;
    let limit = arguments.limit.unwrap_or(DEFAULT_LISTED);
    if !(1..=MAX_LISTED).contains(&limit) {
        return Err(format!("limit must be 1 to {MAX_LISTED}"));
    }
    let role = match (&arguments.role, caller.team()) {
        (None, _) => None,
        (Some(_), None) => return Err("this account's tasks have no roles".into()),
        (Some(named), Some(id)) => {
            let found = team
                .role_team(id)
                .await
                .ok_or("this team was deleted, so its tasks are gone")?;
            Some(named_role(&found, named)?.id.clone())
        }
    };
    let worker = arguments.worker.as_deref().map(str::trim);
    let mut jobs: Vec<TeamJob> = team
        .board()
        .entries()
        .filter(|entry| caller.queue.holds(&entry.job))
        .filter(|entry| {
            role.as_deref()
                .is_none_or(|role| entry.role().is_some_and(|(_, own)| own == role))
        })
        .map(|entry| entry.view(Language::En))
        .filter(|job| {
            states
                .as_ref()
                .is_none_or(|states| states.contains(&job.state))
        })
        .filter(|job| {
            arguments
                .priority
                .is_none_or(|priority| job.priority == priority)
        })
        .filter(|job| worker.is_none_or(|worker| job.helper_name.eq_ignore_ascii_case(worker)))
        .collect();
    view::sort(&mut jobs);
    let names = Names::of(team, caller).await;
    let total = jobs.len();
    let shown = usize::try_from(limit).unwrap_or(usize::MAX).min(total);
    let mut answer = json!({
        "tasks": jobs[..shown].iter().map(|job| view::row(job, &names)).collect::<Vec<_>>(),
    });
    if shown < total {
        answer["more"] = json!(total - shown);
    }
    Ok(answer)
}

pub(super) async fn get(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let JobArguments { job } = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &job)?;
    let names = Names::of(team, caller).await;
    let mut snapshot = view::snapshot(team, &id, &names, true)
        .await
        .ok_or_else(|| format!("there is no task {job}"))?;
    let (spec, criteria) = {
        let board = team.board();
        let entry = board
            .get(&id)
            .ok_or_else(|| format!("there is no task {job}"))?;
        (entry.order.spec.clone(), entry.order.criteria.clone())
    };
    if let Some(spec) = spec {
        snapshot["task"] = json!(spec);
    }
    if let Some(criteria) = criteria {
        snapshot["criteria"] = json!(criteria);
    }
    Ok(snapshot)
}

pub(super) async fn history(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let JobArguments { job } = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &job)?;
    let history = team
        .history(&id)
        .await
        .ok_or_else(|| format!("there is no task {job}"))?;
    let names = Names::of(team, caller).await;
    let last_run = history
        .entries
        .iter()
        .rposition(|entry| matches!(entry, TeamHistoryEntry::Attempt(_)));
    let entries: Vec<Value> = history
        .entries
        .iter()
        .enumerate()
        .map(|(at, entry)| match entry {
            TeamHistoryEntry::Created(created) => json!({
                "kind": "created",
                "by": speaker(created.by),
                "priority": view::priority(created.priority),
                "at": created.at.to_string(),
            }),
            TeamHistoryEntry::Attempt(attempt) => run(attempt, Some(at) == last_run),
            TeamHistoryEntry::Review(review) => {
                let mut shown = json!({
                    "kind": "review",
                    "round": review.round,
                    "by": speaker(review.by),
                    "verdict": match review.verdict {
                        TeamVerdict::Accepted => "accepted",
                        TeamVerdict::SentBack => "sent_back",
                    },
                    "at": review.at.to_string(),
                });
                if !review.text.is_empty() {
                    shown["text"] = json!(review.text);
                }
                if let Some(commit) = &review.commit {
                    shown["commit"] = json!(commit);
                }
                shown
            }
            TeamHistoryEntry::Question { question } => json!({
                "kind": "question",
                "question": view::question(question),
                "at": question.asked_at.to_string(),
            }),
            TeamHistoryEntry::Answer(answer) => json!({
                "kind": "answer",
                "by": speaker(answer.by),
                "text": answer.text,
                "at": answer.at.to_string(),
            }),
            TeamHistoryEntry::Reassigned(reassigned) => json!({
                "kind": "reassigned",
                "by": speaker(reassigned.by),
                "from": worker(&reassigned.from),
                "contextLost": reassigned.context_lost,
                "at": reassigned.at.to_string(),
            }),
            TeamHistoryEntry::Check(check) => crate::team::checks::shown(check),
            TeamHistoryEntry::Retry(retry) => json!({
                "kind": "retry",
                "by": retry.by.map_or("claude_manager", speaker),
                "at": retry.at,
            }),
            TeamHistoryEntry::Cancelled(cancelled) => json!({
                "kind": "cancelled",
                "by": speaker(cancelled.by),
                "at": cancelled.at,
            }),
            // Phase 2 (docs/team-dispatch.md〈第 2 階段〉).
            TeamHistoryEntry::CrossReview(review) => {
                let mut shown = json!({
                    "kind": "cross_review",
                    "round": review.round,
                    "outcome": crate::teams::convert::word(&review.outcome),
                    "at": review.at,
                });
                if let Some(reviewer) = &review.reviewer {
                    shown["reviewer"] = json!(worker(reviewer));
                }
                if review.same_engine {
                    shown["sameEngine"] = json!(true);
                }
                if let Some(summary) = &review.summary {
                    shown["summary"] = json!(summary);
                }
                if !review.findings.is_empty() {
                    shown["findings"] = json!(review.findings);
                }
                shown
            }
            TeamHistoryEntry::Escalated(escalated) => json!({
                "kind": "escalated",
                "level": escalated.level,
                "rejections": escalated.rejections,
                "from": worker(&escalated.from),
                "at": escalated.at,
            }),
            TeamHistoryEntry::Merge(merge) => {
                let mut shown = json!({
                    "kind": "merge",
                    "outcome": crate::teams::convert::word(&merge.outcome),
                    "branch": merge.branch,
                    "commit": merge.commit,
                    "at": merge.at,
                });
                if let Some(commit) = &merge.merge_commit {
                    shown["mergeCommit"] = json!(commit);
                }
                if !merge.conflict_files.is_empty() {
                    shown["conflictFiles"] = json!(merge.conflict_files);
                }
                if let Some(note) = &merge.note {
                    shown["note"] = json!(note);
                }
                shown
            }
        })
        .collect();
    let mut answer = json!({
        "id": names.get(&id),
        "task": history.task,
        "entries": entries,
    });
    if let Some(criteria) = &history.criteria {
        answer["criteria"] = json!(criteria);
    }
    Ok(answer)
}

pub(super) async fn factory(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let NoArguments {} = parse(arguments)?;
    caller.admitted(team).await?;
    let is_running = factory_running(team, caller).await?;
    let mut jobs: Vec<TeamJob> = team
        .board()
        .entries()
        .filter(|entry| caller.queue.holds(&entry.job))
        .map(|entry| entry.view(Language::En))
        .collect();
    view::sort(&mut jobs);
    let mut counts = BTreeMap::new();
    for job in &jobs {
        *counts.entry(view::state(job.state)).or_insert(0_usize) += 1;
    }
    let names = Names::of(team, caller).await;
    let in_review: Vec<String> = jobs
        .iter()
        .filter(|job| job.state == TeamJobState::Review)
        .map(view::shown_id)
        .collect();
    let next: Vec<Value> = jobs
        .iter()
        .filter(|job| {
            matches!(
                job.state,
                TeamJobState::Queued | TeamJobState::ChangesRequested
            )
        })
        .take(NEXT_SHOWN)
        .map(|job| view::row(job, &names))
        .collect();
    let mut answer = json!({
        "factory": if is_running { "running" } else { "paused" },
        "counts": counts,
    });
    if !in_review.is_empty() {
        answer["review"] = json!(in_review);
    }
    if !next.is_empty() {
        answer["next"] = json!(next);
    }
    Ok(answer)
}

/// Whether waiting tasks of the caller's queue start: its own factory switch, or its team's.
pub(in crate::team) async fn factory_running(team: &Team, caller: &Caller) -> Result<bool, String> {
    match caller.team() {
        Some(id) => team
            .role_team(id)
            .await
            .map(|found| found.factory_running)
            .ok_or_else(|| "this team was deleted, so its tasks are gone".to_owned()),
        None => Ok(team.settings(caller.leader).await?.factory_running),
    }
}

/// A role of `team` by its id or name, members or not (`create::role_for` wants members).
pub(in crate::team) fn named_role<'a>(
    team: &'a cm_proto::Team,
    named: &str,
) -> Result<&'a cm_proto::TeamRole, String> {
    let named = named.trim();
    let wanted = named.to_lowercase();
    team.roles
        .iter()
        .find(|role| role.id == named)
        .or_else(|| {
            team.roles
                .iter()
                .find(|role| crate::team::roles::duty::role_name(role).to_lowercase() == wanted)
        })
        .ok_or_else(|| {
            format!(
                "the team has no role {}; the roles tool lists them",
                crate::team::stream::clean(named, 40)
            )
        })
}

/// One run of a helper; reports of earlier runs are cut short.
fn run(attempt: &TeamAttempt, is_last: bool) -> Value {
    let mut shown = json!({
        "kind": "run",
        "helper": worker(&attempt.worker),
        "cause": match attempt.cause {
            TeamAttemptCause::Task => "task",
            TeamAttemptCause::Continue => "continue",
            TeamAttemptCause::Reply => "reply",
            TeamAttemptCause::Fix => "fix",
            TeamAttemptCause::Retry => "retry",
        },
        "branch": attempt.branch,
        "outcome": view::state(attempt.outcome),
        "workedSeconds": attempt.worked_seconds,
        "startedAt": attempt.started_at.to_string(),
        "endedAt": attempt.ended_at.to_string(),
    });
    if let Some(round) = attempt.answers {
        shown["answers"] = json!(round);
    }
    if let Some(head) = &attempt.head {
        shown["head"] = json!(head);
    }
    if let Some(note) = &attempt.note {
        shown["note"] = json!(note);
    }
    if let Some(diff_stat) = &attempt.diff_stat {
        shown["diffStat"] = json!(diff_stat);
    }
    if !attempt.commits.is_empty() {
        shown["commits"] = json!(attempt.commits);
    }
    if let Some(text) = &attempt.report {
        shown["report"] = if is_last {
            json!(report::returned(text))
        } else {
            json!(shortened(text, EARLIER_REPORT_CHARS))
        };
    }
    shown
}

fn shortened(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{} […]", &text[..end]),
        None => text.to_owned(),
    }
}

fn worker(worker: &TeamWorker) -> String {
    worker.name.clone()
}

fn speaker(speaker: TeamSpeaker) -> &'static str {
    match speaker {
        TeamSpeaker::Leader => "main_account",
        TeamSpeaker::User => "user",
        TeamSpeaker::Helper => "helper",
        TeamSpeaker::Check => "automatic_check",
        TeamSpeaker::Reviewer => "cross_reviewer",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_reports_are_cut_at_a_character() {
        assert_eq!(shortened("short", 10), "short");
        assert_eq!(shortened("測試報告內容", 2), "測試 […]");
    }
}
