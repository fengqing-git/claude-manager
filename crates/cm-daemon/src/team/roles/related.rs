//! What touches a task in its team (`team.related`, the `team_status` tool): the team's other
//! unfinished tasks in the same repository, those changing the same folders first; the tasks
//! waiting for it; and the tasks it waits for, with the start of their reports. Only tasks of
//! the same team, and never a task's text or a whole report.

use std::collections::BTreeSet;

use cm_proto::{MAX_RELATED_TASKS, TeamRelated, TeamRelatedTask};

use super::super::Team;
use super::super::board::{Board, Entry, is_finished};
use super::pack::member_of;
use super::place::team_of;
use super::secrets;

/// Most shared folders named for one task.
const MAX_SHARED_PATHS: usize = 5;
/// The start of an upstream task's report, in characters.
const SUMMARY_CHARS: usize = 500;
/// Stands for the repository's own folder, for files at its top.
const TOP: &str = ".";

impl Team {
    /// See [`related`].
    pub(in crate::team) fn related(&self, job: &str) -> Option<TeamRelated> {
        related(&self.board(), job)
    }
}

/// What touches `job` in its team; `None` for a task the board does not have and one of no
/// team.
pub(in crate::team) fn related(board: &Board, job: &str) -> Option<TeamRelated> {
    let own = board.get(job)?;
    let team = team_of(&own.job)?;
    let in_team = |entry: &&Entry| entry.job.id != job && team_of(&entry.job) == Some(team);
    let own_repository = repository(own);
    let own_folders = folders(own);
    let mut same: Vec<(usize, &Entry, Vec<String>)> = board
        .entries()
        .filter(in_team)
        .filter(|entry| !is_finished(entry.job.state) && repository(entry) == own_repository)
        .map(|entry| {
            let shared: BTreeSet<String> =
                own_folders.intersection(&folders(entry)).cloned().collect();
            (shared.len(), entry, deepest(&shared))
        })
        .collect();
    same.sort_by(|(first_count, first, _), (second_count, second, _)| {
        second_count
            .cmp(first_count)
            .then_with(|| first.job.created_at.cmp(&second.job.created_at))
            .then_with(|| first.job.id.cmp(&second.job.id))
    });
    let same_folder = same
        .into_iter()
        .take(MAX_RELATED_TASKS)
        .map(|(_, entry, shared_paths)| TeamRelatedTask {
            shared_paths,
            ..task(entry)
        })
        .collect();
    let mut waiting: Vec<&Entry> = board
        .entries()
        .filter(in_team)
        .filter(|entry| {
            !is_finished(entry.job.state) && entry.job.depends_on.iter().any(|id| id == job)
        })
        .collect();
    waiting.sort_by(|first, second| {
        first
            .job
            .created_at
            .cmp(&second.job.created_at)
            .then_with(|| first.job.id.cmp(&second.job.id))
    });
    let waiting_on_me = waiting
        .into_iter()
        .take(MAX_RELATED_TASKS)
        .map(task)
        .collect();
    let upstream = own
        .job
        .depends_on
        .iter()
        .filter_map(|id| board.get(id))
        .filter(|entry| in_team(entry))
        .take(MAX_RELATED_TASKS)
        .map(|entry| TeamRelatedTask {
            summary: entry.job.summary.as_deref().and_then(summary),
            ..task(entry)
        })
        .collect();
    Some(TeamRelated {
        job: job.to_owned(),
        same_folder,
        waiting_on_me,
        upstream,
    })
}

/// Another task as a member sees it: no text, no report.
fn task(entry: &Entry) -> TeamRelatedTask {
    TeamRelatedTask {
        job: entry.job.id.clone(),
        title: secrets::strip(&entry.job.title).0,
        role: entry
            .job
            .place
            .as_ref()
            .and_then(|place| place.role.clone()),
        worker: member_of(entry),
        state: entry.job.state,
        step: entry
            .job
            .step
            .as_deref()
            .map(|step| secrets::strip(step).0)
            .filter(|step| !step.trim().is_empty()),
        until: entry.job.waiting.as_ref().and_then(|waiting| waiting.until),
        shared_paths: Vec::new(),
        summary: None,
    }
}

/// The repository a task works in, as the folder it names or its worktree's.
fn repository(entry: &Entry) -> String {
    if entry.job.folder.is_empty() {
        entry
            .repository()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    } else {
        entry.job.folder.clone()
    }
}

/// Every folder holding a file the task changed, as git last said: `src` and `src/team` for
/// `src/team/a.rs`, [`TOP`] for a file at the top.
fn folders(entry: &Entry) -> BTreeSet<String> {
    let mut folders = BTreeSet::new();
    for file in entry.outcome.iter().flat_map(|outcome| &outcome.files) {
        let path = file.path.trim_matches('/');
        let mut parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        parts.pop();
        if parts.is_empty() {
            folders.insert(TOP.to_owned());
        }
        for end in 1..=parts.len() {
            folders.insert(parts[..end].join("/"));
        }
    }
    folders
}

/// The shared folders without those another one is inside, deepest first.
fn deepest(shared: &BTreeSet<String>) -> Vec<String> {
    let mut kept: Vec<&String> = shared
        .iter()
        .filter(|folder| {
            *folder == TOP
                || !shared.iter().any(|other| {
                    other.len() > folder.len() && other.starts_with(&format!("{folder}/"))
                })
        })
        .collect();
    kept.sort_by(|first, second| {
        second
            .matches('/')
            .count()
            .cmp(&first.matches('/').count())
            .then_with(|| first.cmp(second))
    });
    kept.into_iter().take(MAX_SHARED_PATHS).cloned().collect()
}

/// The start of a report: its secret lines left out, at most [`SUMMARY_CHARS`].
fn summary(report: &str) -> Option<String> {
    let (text, _) = secrets::strip(report.trim());
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= SUMMARY_CHARS {
        return Some(text.to_owned());
    }
    let mut cut: String = text.chars().take(SUMMARY_CHARS - 1).collect();
    cut.push('…');
    Some(cut)
}

#[cfg(test)]
#[path = "related_tests.rs"]
mod tests;
