//! Making a task's worktree (`docs/delegation.md`〈建立 worktree〉): git in Linux creates every
//! file through the shared folder, which takes minutes for a large repository on a busy
//! computer. One worktree is made at a time per repository, and [`MAX_MAKING`] at once in all
//! of them, so that tasks do not slow each other down; a task waiting for its turn says where
//! it is in line. One that takes too long is stopped, what it left is taken away, and it is
//! tried again.

use std::path::PathBuf;
use std::time::Duration;

use tokio::time::Instant;

use super::Team;
use super::git::{Git, Listed, Unran};
use super::naming;
use super::note::Note;
use super::runner::Task;

#[path = "worktree_line.rs"]
mod line;

pub(super) use self::line::Worktrees;
use self::line::{Place, Turn, Waiting};

/// How long `git worktree add` (or `remove`) may take.
pub(super) const WORKTREE_LIMIT: Duration = Duration::from_secs(10 * 60);
/// Tries at a worktree that takes too long to make, the first included.
pub(super) const TRIES: u32 = 3;
/// The wait before the second try; it doubles before each next one.
const PAUSE: Duration = Duration::from_secs(30);
/// No new try starts once making the worktree has taken this long since its turn came.
const BUDGET: Duration = Duration::from_secs(30 * 60);
/// Worktrees made at once in every repository and account. Each runs
/// `git_worktrees::CHECKOUT_WORKERS` git processes that create files; two of them fill the 16
/// workers of one account's shared-folder device, and more only share the same Mac disk among
/// more tasks, so each would finish later.
pub(in crate::team) const MAX_MAKING: usize = 2;

/// Alternative branch names tried when the task's own is taken.
const MAX_ALTERNATIVES: u32 = 3;

/// How long making a worktree may take.
#[derive(Debug, Clone, Copy)]
pub(super) struct Times {
    pub(super) limit: Duration,
    pub(super) pause: Duration,
    pub(super) budget: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            limit: WORKTREE_LIMIT,
            pause: PAUSE,
            budget: BUDGET,
        }
    }
}

/// The wait before try `next` (2 or later).
fn pause_before(times: &Times, next: u32) -> Duration {
    times
        .pause
        .saturating_mul(1 << next.saturating_sub(2).min(4))
}

/// How git taking too long to make a worktree starts, as `git.rs` says it, and what `place`
/// adds once it stops trying: recovery tries the task again by this (`recovery::is_slow_git`).
const SLOW_ADD: &str = "git worktree took longer than ";
const SLOW_TRIED: &str = "; tried ";
const SLOW_END: &str = " being made at once";

/// What `place` says when git kept taking too long.
fn too_slow(problem: &str, tries: u32, seconds: u64, making: usize) -> String {
    let worktrees = if making == 1 { "worktree" } else { "worktrees" };
    format!(
        "{problem}{SLOW_TRIED}{tries} times, the last for {seconds} seconds, with {making} \
         {worktrees}{SLOW_END}"
    )
}

/// Whether `problem` is exactly what [`too_slow`] says of a `git worktree add` git did not
/// finish in time: not git's own words that happen to say something took long.
pub(super) fn is_too_slow(problem: &str) -> bool {
    problem
        .strip_prefix(SLOW_ADD)
        .and_then(|rest| rest.split_once(SLOW_TRIED))
        .is_some_and(|(limit, _)| {
            limit.ends_with(" minutes") || limit.ends_with(" seconds") || limit == "a minute"
        })
        && problem.ends_with(SLOW_END)
}

/// The turn to make a worktree in `repository`, once it comes; the task says `after` then, if
/// it had to wait.
async fn take_turn(
    team: &Team,
    id: &str,
    base: &str,
    repository: &std::path::Path,
    after: Option<Note>,
) -> Turn {
    match team.worktrees.try_turn(repository) {
        Ok(turn) => turn,
        Err(waiting) => {
            let turn = wait_in_line(team, id, base, waiting).await;
            // Its turn: it no longer waits while git makes its worktree.
            team.change(id, true, |entry| entry.note = after).await;
            turn
        }
    }
}

/// Waits for the turn, saying where the task is in line whenever that changes.
async fn wait_in_line(team: &Team, id: &str, base: &str, mut waiting: Waiting) -> Turn {
    let base = base.get(..12).unwrap_or(base).to_owned();
    let mut said: Option<Place> = None;
    loop {
        if let Some(place) = waiting.place()
            && said != Some(place)
        {
            if said.is_none() {
                tracing::info!(
                    job = id,
                    is_capacity = place.is_capacity,
                    ahead = place.ahead,
                    "a task waits for its turn to make its worktree"
                );
            }
            let note = Note::WorktreeQueued {
                base: base.clone(),
                is_capacity: place.is_capacity,
                ahead: place.ahead,
            };
            // Stored once; the place in line only matters while it waits.
            team.change(id, said.is_none(), |entry| entry.note = Some(note))
                .await;
            said = Some(place);
        }
        if let Some(turn) = waiting.next().await {
            return turn;
        }
    }
}

/// Where a new task works.
pub(super) struct Placed {
    pub(super) commit: String,
    pub(super) branch: String,
    pub(super) worktree: PathBuf,
}

/// Creates the branch and worktree from `base` once its turn comes (see [`Worktrees`]). When
/// the task's own branch or folder is taken (a task cleared long ago may have left them), the
/// next free alternative is used and the task says so. Git taking too long is stopped, what
/// it left is taken away, and it is tried again a few times.
pub(super) async fn place(
    team: &Team,
    id: &str,
    task: &Task,
    git: &Git<'_>,
    base: &str,
) -> Result<Placed, String> {
    let commit = git.commit(&task.base_folder, base).await?;
    let saved = commit.clone();
    team.change(id, true, |entry| entry.base = saved).await;
    git.exclude_worktrees(&task.repository).await?;
    let slug = naming::slug_of(&task.branch)
        .map(str::to_owned)
        .ok_or("the task's branch name is not valid")?;
    let (mut branch, mut worktree) = (task.branch.clone(), task.worktree.clone());
    // What the task said before it waited or tried again, said again once placed.
    let shown = team.board().get(id).and_then(|entry| entry.note.clone());
    let mut is_noted = false;
    let mut turn = take_turn(team, id, base, &task.repository, shown.clone()).await;
    let times = team.worktrees.times();
    let turn_at = Instant::now();
    let (mut attempt, mut tries) = (1, 1);
    loop {
        let place = super::runner::guest(&worktree)?;
        let try_at = Instant::now();
        let added = git
            .add_worktree(&task.repository, &branch, &place, &commit, times.limit)
            .await;
        let problem = match added {
            Ok(()) => break,
            Err(Unran::TooSlow(problem)) => {
                let seconds = try_at.elapsed().as_secs();
                let making = team.worktrees.making();
                tracing::warn!(
                    job = id,
                    seconds,
                    making,
                    tries,
                    "making a task's worktree took too long"
                );
                git.remove_unfinished(&task.repository, &branch, &place, &commit, times.limit)
                    .await?;
                let pause = pause_before(&times, tries + 1);
                if tries >= TRIES || turn_at.elapsed() + pause + times.limit > times.budget {
                    return Err(too_slow(&problem, tries, seconds, making));
                }
                tries += 1;
                let note = Note::Retrying {
                    attempt: tries,
                    of: TRIES,
                    reason: problem,
                };
                team.change(id, true, |entry| entry.note = Some(note.clone()))
                    .await;
                is_noted = true;
                // Others go meanwhile: the pause holds no turn.
                drop(turn);
                tokio::time::sleep(pause).await;
                turn = take_turn(team, id, base, &task.repository, Some(note)).await;
                continue;
            }
            Err(Unran::Failed(problem)) => problem,
        };
        if !problem.contains("already exists") {
            return Err(problem);
        }
        match git.listed_worktree(&task.repository, &place).await {
            // Its own, from a try that failed as it started (`recovery`): it goes on there.
            Some(Listed {
                branch: Some(found),
                is_locked: false,
            }) if found == branch => {
                tracing::info!(job = id, "a new try works in the task's own worktree");
                break;
            }
            // Left by a try stopped while git made it: never finished, so made again.
            Some(Listed {
                is_locked: true, ..
            }) if tries < TRIES => {
                tracing::info!(
                    job = id,
                    "the task's worktree was never finished; making it again"
                );
                git.remove_unfinished(&task.repository, &branch, &place, &commit, times.limit)
                    .await?;
                tries += 1;
            }
            _ if attempt <= MAX_ALTERNATIVES => {
                attempt += 1;
                let name = naming::alternative(id, attempt);
                branch = naming::branch(&slug, &name);
                worktree = naming::worktree(&task.repository, &slug, &name);
            }
            _ => return Err(problem),
        }
    }
    drop(turn);
    if is_noted {
        team.change(id, true, |entry| entry.note = shown).await;
    }
    // Git on this computer (an agent's, the user's) reads the worktree too; a link it cannot
    // follow only matters there, so a failure here does not stop the task.
    let guest_repository = super::runner::guest(&task.repository)?;
    let relinked = git
        .relink_worktree(
            &task.repository,
            &super::runner::guest(&worktree)?,
            &guest_repository,
        )
        .await;
    if relinked.is_err() {
        tracing::warn!(job = id, "could not make the worktree's git link relative");
    }
    if branch != task.branch {
        let (saved_branch, saved_worktree) = (branch.clone(), worktree.display().to_string());
        let note = Note::BranchTaken {
            taken: task.branch.clone(),
            used: branch.clone(),
        };
        team.change(id, true, |entry| {
            entry.job.branch = saved_branch;
            entry.job.worktree = saved_worktree;
            entry.note = Some(note);
        })
        .await;
    }
    Ok(Placed {
        commit,
        branch,
        worktree,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_between_tries_doubles() {
        let times = Times::default();
        assert_eq!(pause_before(&times, 2), Duration::from_secs(30));
        assert_eq!(pause_before(&times, 3), Duration::from_secs(60));
    }
}
