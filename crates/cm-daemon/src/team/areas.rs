//! Area locks (範圍鎖, `docs/team-dispatch.md`〈範圍鎖〉): two tasks of one repository whose
//! areas overlap never work at once. A task holds its areas from its start until it ends, or,
//! once accepted, until it is merged into its goal's integration branch. One that has not
//! started waits for the holders and holds nothing meanwhile, so no two tasks wait for each
//! other.

use std::collections::HashSet;

use cm_proto::{TeamJobState, TeamWaitReason, TeamWaiting};

use super::board::{Board, Entry};

/// Holders a wait names at most, earliest started first.
const MAX_HOLDERS: usize = 8;

/// Whether an area of `a` and one of `b` are the same folder or one holds the other, by whole
/// path segments (`src/a` covers `src/a/b`, not `src/ab`), in any case: the Mac's file system
/// does not tell `Src` from `src` by default, so it rather locks too much.
pub(in crate::team) fn overlaps(a: &[String], b: &[String]) -> bool {
    let a: Vec<String> = a.iter().map(|area| area.to_lowercase()).collect();
    let b: Vec<String> = b.iter().map(|area| area.to_lowercase()).collect();
    a.iter().any(|one| {
        b.iter()
            .any(|other| covers(one, other) || covers(other, one))
    })
}

fn covers(folder: &str, path: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Why task `id` may not start now: a task of its repository holds an area it needs. Only a
/// task that would start without a worktree of its own asks; `starting` are the tasks this pass
/// starts already, which hold theirs from now on.
pub(in crate::team) fn area_wait(
    board: &Board,
    id: &str,
    starting: &HashSet<String>,
) -> Option<TeamWaiting> {
    let entry = board.get(id)?;
    let areas = locked_areas(entry)?;
    if has_worktree(entry) {
        return None;
    }
    let mut holders: Vec<&Entry> = board
        .entries()
        .filter(|other| other.job.id != id && other.job.folder == entry.job.folder)
        .filter(|other| starting.contains(&other.job.id) || holds(other))
        .filter(|other| locked_areas(other).is_some_and(|theirs| overlaps(areas, theirs)))
        .filter(|other| !is_exempt(entry, other))
        .collect();
    if holders.is_empty() {
        return None;
    }
    holders.sort_by(|first, second| {
        started(first)
            .cmp(&started(second))
            .then_with(|| first.job.id.cmp(&second.job.id))
    });
    Some(TeamWaiting {
        reason: TeamWaitReason::AreaLocked,
        jobs: holders
            .into_iter()
            .take(MAX_HOLDERS)
            .map(|holder| holder.job.id.clone())
            .collect(),
        until: None,
        rest: None,
        window: None,
        worker: None,
    })
}

/// The areas a task locks: none for one without areas, an integration task or a review task.
fn locked_areas(entry: &Entry) -> Option<&[String]> {
    let place = entry.job.place.as_ref()?;
    if place.flow.integrates.is_some() || place.flow.reviews.is_some() {
        return None;
    }
    let areas = place.work.as_ref().map(|work| work.areas.as_slice())?;
    (!areas.is_empty()).then_some(areas)
}

fn has_worktree(entry: &Entry) -> bool {
    !entry.job.worktree.is_empty() && !entry.job.cleaned
}

/// Whether a task holds its areas now: it started and has not ended, or it was accepted and
/// waits to be merged.
fn holds(entry: &Entry) -> bool {
    match entry.job.state {
        TeamJobState::Starting | TeamJobState::Working | TeamJobState::Pausing => true,
        TeamJobState::Paused
        | TeamJobState::WaitingAnswer
        | TeamJobState::Review
        | TeamJobState::ChangesRequested
        | TeamJobState::Queued => has_worktree(entry),
        TeamJobState::Done => entry
            .job
            .place
            .as_ref()
            .and_then(|place| place.flow.merge.as_ref())
            .is_some_and(|merge| merge.state.is_pending()),
        TeamJobState::Failed | TeamJobState::Cancelled => false,
    }
}

/// Either task says their changes never meet (`noConflictWith`).
fn is_exempt(first: &Entry, second: &Entry) -> bool {
    let names = |entry: &Entry, other: &Entry| {
        entry
            .job
            .place
            .as_ref()
            .and_then(|place| place.work.as_ref())
            .is_some_and(|work| work.no_conflict_with.contains(&other.job.id))
    };
    names(first, second) || names(second, first)
}

fn started(entry: &Entry) -> jiff::Timestamp {
    entry.job.run_started_at.unwrap_or(entry.job.created_at)
}

#[cfg(test)]
#[path = "areas_tests.rs"]
mod tests;
