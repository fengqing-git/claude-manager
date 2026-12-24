//! Deleting what a clean-up set aside (`leftovers.rs`) on this computer. Linux marks the folder
//! as being deleted, renamed or marked inside, as before (`git_aside::CLEAR_AWAY`); the daemon
//! then deletes it here, where a file takes one step instead of a request through the shared
//! folder, and the rest of that Linux's file requests do not wait behind it. One folder at a
//! time per repository, in the background; what cannot be deleted yet stays for the
//! repository's next clean-up. A folder this computer cannot reach is deleted in Linux, as
//! before, and so is every one on Windows for now ([`DELETES_HERE`]). One with another disk
//! mounted in it is deleted by neither.

mod line;
mod remove;
#[cfg(test)]
#[cfg(unix)]
mod tests;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::path::Path;

pub(crate) use self::line::Clearing;
use self::remove::Outcome;
#[cfg(unix)]
use self::unix::Folder;
#[cfg(windows)]
use self::windows::Folder;
use super::Team;
use super::git::Git;
use super::leftovers::{ASIDE_PREFIX, GONE_PREFIX, mark_name, worktree_in};
use super::naming::WORKTREES;

/// Whether this computer deletes what clean-ups set aside. Not yet on Windows, where its steps
/// (`windows.rs`) never ran on a real computer: Linux deletes there, as before, until they have.
const DELETES_HERE: bool = !cfg!(windows);

/// A folder a clean-up set aside, by its name in the repository's worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    name: String,
    /// The file in it that says it is being deleted, for one that kept the name it was set
    /// aside under: it goes last, once nothing else is left, so that nothing is put back.
    mark: Option<String>,
}

impl Target {
    /// `.cm-task-gone.<worktree>.<random>`, or `.cm-task-aside.<worktree>.<random>` with its
    /// mark; nothing else is ever deleted here.
    fn named(name: &str) -> Option<Self> {
        if worktree_in(name, GONE_PREFIX).is_some() {
            return Some(Self {
                name: name.to_owned(),
                mark: None,
            });
        }
        worktree_in(name, ASIDE_PREFIX)?;
        Some(Self {
            name: name.to_owned(),
            mark: Some(mark_name(name)?),
        })
    }
}

impl Team {
    /// Deletes `aside`, a folder a clean-up set aside in `repository`'s worktrees (both on this
    /// computer): marked in Linux as being deleted, then deleted here in the background, or in
    /// Linux as before when this computer cannot reach it. The caller holds the repository's
    /// clean-up turn.
    pub(crate) async fn clear_away(&self, git: &Git<'_>, repository: &Path, aside: &Path) {
        if !DELETES_HERE {
            if let Some(place) = cm_instance::guest_path(aside) {
                git.clear_in_linux(repository, &place).await;
            }
            return;
        }
        let Some(asked) = aside
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(Target::named)
        else {
            return;
        };
        let worktrees = repository.join(WORKTREES);
        if self.clearing.has(&worktrees, &asked) {
            return;
        }
        // One renamed already says by its name that it is being deleted.
        let target = if asked.mark.is_none() {
            asked
        } else {
            let Some(place) = cm_instance::guest_path(aside) else {
                return;
            };
            let Some(name) = git.mark_gone(repository, &place).await else {
                return;
            };
            let Some(target) = Target::named(&name) else {
                tracing::warn!("Linux named something else than what it marked as being deleted");
                return;
            };
            if self.clearing.has(&worktrees, &target) {
                return;
            }
            target
        };
        let probed = {
            let (worktrees, target) = (worktrees.clone(), target.clone());
            tokio::task::spawn_blocking(move || {
                remove::probe::<Folder>(&worktrees, &target).map_err(|error| {
                    let for_linux = remove::probe_for_linux::<Folder>(&worktrees, &target);
                    (error, for_linux)
                })
            })
            .await
        };
        match probed {
            Ok(Ok(())) => self.clearing.start(worktrees, target),
            Ok(Err((error, Ok(())))) => {
                tracing::info!(%error, "files set aside are deleted in Linux: this computer cannot reach them");
                if let Some(place) = cm_instance::guest_path(&worktrees.join(&target.name)) {
                    git.clear_in_linux(repository, &place).await;
                }
            }
            Ok(Err((_, Err(error)))) => report(&Outcome::Refused(error)),
            Err(_) => {}
        }
    }
}

fn report(outcome: &Outcome) {
    match outcome {
        Outcome::Gone => tracing::debug!("deleted files a clean-up set aside"),
        Outcome::Left(left) => {
            tracing::info!(
                left,
                "some files a clean-up set aside stay for its next clean-up"
            );
        }
        Outcome::Refused(error) => {
            tracing::warn!(%error, "files a clean-up set aside were not deleted");
        }
    }
}
