//! Spare worktrees: made ahead of time in a repository, and claimed by a task at its first start
//! by moving one to the task's place, so that it does not wait for every file to be written.
//! A spare is named after the commit it was made at: one that is not there any more, or holds
//! anything, was used by someone and is left alone.

use std::path::{Path, PathBuf};

use cm_proto::MAX_CREW_SPARE_WORKTREES;

use super::gone::is_gone;
use super::scan::{self, SPARE};
use super::{GoalGit, LinuxRepos, Site, guest, held, worktree_path};
use crate::team::git::{CHECKOUT_WORKERS, Listed, NO_HOOKS, failed, plain};
use crate::team::live::token;
use crate::team::worktrees::WORKTREE_LIMIT;

/// As much of the commit as the name of a spare holds.
const NAMED_COMMIT: usize = 12;
/// Git's own reason for the lock on a worktree it is making.
const MAKING: &str = "initializing";

/// Whether the HEAD of the spare at `worktree` is where it was made.
pub(super) fn is_as_made(worktree: &Path, head: Option<&str>) -> bool {
    let made_at = worktree
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(SPARE))
        .and_then(|name| name.get(..NAMED_COMMIT));
    made_at
        .zip(head)
        .is_some_and(|(made_at, head)| head.starts_with(made_at))
}

/// The spare folders of `repository`, and every one of them as git has it.
async fn spare_folders(repository: &Path) -> Result<Vec<PathBuf>, String> {
    let repository = repository.to_owned();
    tokio::task::spawn_blocking(move || {
        scan::managed(&repository)
            .into_iter()
            .filter(|each| each.is_spare)
            .map(|each| each.path)
            .collect()
    })
    .await
    .map_err(|_| "the repository's worktrees could not be read".to_owned())
}

/// The lock on a repository's spares.
pub(super) fn lock_name(repository: &Path) -> String {
    format!("spares:{}", repository.display())
}

enum Spare {
    /// Nothing was done in it: a task may take it.
    Ready,
    /// Git did not finish making it.
    Unfinished,
    /// Someone used it, or it is no worktree of git's.
    Used,
}

impl LinuxRepos {
    /// Moves a spare to `worktree` and puts it on the new branch `branch` at `head`; false when
    /// there is none to take or it could not be, and the worktree is to be made as usual.
    pub(super) async fn claim_spare(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        branch: &str,
        head: &str,
    ) -> bool {
        self.try_claim(site, worktree, branch, head)
            .await
            .unwrap_or_else(|problem| {
                tracing::warn!(problem, "could not use a spare worktree");
                false
            })
    }

    async fn try_claim(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        branch: &str,
        head: &str,
    ) -> Result<bool, String> {
        if spare_folders(&site.repository).await?.is_empty()
            || !is_gone(worktree).await
            || site.here().branch_commit(branch).await?.is_some()
            || self.listed(site, worktree).await?.is_some()
        {
            return Ok(false);
        }
        let lock = self.lock(&lock_name(&site.repository));
        let _held = lock.lock().await;
        for spare in spare_folders(&site.repository).await? {
            if !matches!(self.spare(site, &spare).await?, Spare::Ready) {
                continue;
            }
            self.take_spare(site, &spare, worktree, branch, head)
                .await?;
            return Ok(true);
        }
        Ok(false)
    }

    async fn take_spare(
        &self,
        site: &Site<'_>,
        spare: &Path,
        worktree: &Path,
        branch: &str,
        head: &str,
    ) -> Result<(), String> {
        let (from, place) = (guest(spare)?, guest(worktree)?);
        let git = site.git();
        let moved = git
            .run_with(
                &site.repository,
                &["worktree", "move", &from, &place],
                plain(),
                WORKTREE_LIMIT,
            )
            .await
            .map_err(crate::team::git::Unran::into_text)?;
        if moved.code != Some(0) {
            return Err(failed("git worktree move", &moved));
        }
        self.relink(site, &place).await?;
        let workers = format!("checkout.workers={CHECKOUT_WORKERS}");
        let checkout = [
            "-c", &workers, "-c", NO_HOOKS, "checkout", "--quiet", "-b", branch, head, "--",
        ];
        let ran = git
            .run_with(worktree, &checkout, plain(), WORKTREE_LIMIT)
            .await;
        let problem = match ran {
            Ok(ran) if ran.code == Some(0) => return Ok(()),
            Ok(ran) => failed("git checkout", &ran),
            Err(problem) => problem.into_text(),
        };
        // It was a spare a moment ago: nothing in it is anyone's.
        let remove = ["worktree", "remove", "--force", "--force", &place];
        git.run_within(&site.repository, &remove, WORKTREE_LIMIT)
            .await?;
        let name = format!("refs/heads/{branch}");
        let _ = git
            .run(&site.repository, &["update-ref", "-d", &name, head])
            .await;
        Err(problem)
    }

    async fn relink(&self, site: &Site<'_>, place: &str) -> Result<(), String> {
        let repository = guest(&site.repository)?;
        let linked = site
            .git()
            .relink_worktree(&site.repository, place, &repository)
            .await;
        if linked.is_err() {
            tracing::warn!("could not make a worktree's git link relative");
        }
        Ok(())
    }

    async fn spare(&self, site: &Site<'_>, spare: &Path) -> Result<Spare, String> {
        Ok(match self.listed(site, spare).await? {
            Some(Listed {
                lock: Some(reason), ..
            }) if reason == MAKING => Spare::Unfinished,
            Some(Listed {
                lock: None,
                branch: None,
                head,
                is_prunable: false,
            }) if is_as_made(spare, head.as_deref()) => {
                if self.is_clean(site, spare).await? {
                    Spare::Ready
                } else {
                    Spare::Used
                }
            }
            _ => Spare::Used,
        })
    }

    /// Whether git finds nothing in `spare`, nor in its index: asked again only once something
    /// in it changed.
    async fn is_clean(&self, site: &Site<'_>, spare: &Path) -> Result<bool, String> {
        // Looked at here first, so that what changes while git looks shows the next time.
        let held = held::held(&site.repository, spare).await;
        let holds = held.map(|held| held.mark);
        if let Some(is_clean) = self.spares_seen.was_clean(spare, holds) {
            return Ok(is_clean);
        }
        let status = [
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--ignored",
        ];
        let _turn = site.turn(spare).await;
        let ran = site.git().run(spare, &status).await?;
        let is_clean = ran.code == Some(0) && ran.stdout.trim().is_empty();
        let holds = holds.filter(|_| ran.code == Some(0));
        self.spares_seen.found(spare, holds, is_clean);
        Ok(is_clean)
    }

    /// Keeps `want` spares ready in the goal's repository, while an account of its project runs:
    /// takes away those over, and makes at most one that is missing. How many are ready then.
    pub(super) async fn keep_spares(&self, goal: GoalGit, want: u32) -> Result<u32, String> {
        let site = self.site_up(&goal).await?;
        let want = want.min(MAX_CREW_SPARE_WORKTREES);
        let mut ready = 0_u32;
        let mut used = 0_u32;
        {
            let lock = self.lock(&lock_name(&site.repository));
            let _held = lock.lock().await;
            let spares = spare_folders(&site.repository).await?;
            let worktrees = worktree_path(&site.repository, "");
            self.spares_seen.keep_only(&worktrees, &spares);
            for spare in spares {
                match self.spare(&site, &spare).await? {
                    Spare::Ready if ready < want => ready += 1,
                    Spare::Ready => self.remove_worktree(&site, &spare).await?,
                    Spare::Unfinished => {
                        let place = guest(&spare)?;
                        let remove = ["worktree", "remove", "--force", "--force", &place];
                        site.git()
                            .run_within(&site.repository, &remove, WORKTREE_LIMIT)
                            .await?;
                    }
                    Spare::Used => used += 1,
                }
            }
        }
        // Those someone used stay; they must not make the pool grow without end.
        if ready < want && used < MAX_CREW_SPARE_WORKTREES {
            ready += u32::from(self.make_spare(&site, &goal).await?);
        }
        Ok(ready)
    }

    /// Makes one spare, unless worktrees wait to be made: those are tasks that wait to start.
    async fn make_spare(&self, site: &Site<'_>, goal: &GoalGit) -> Result<bool, String> {
        let Ok(_turn) = self.team.worktrees().try_turn(&site.repository) else {
            return Ok(false);
        };
        let repo = site.here();
        let work = match &goal.placed.work_branch {
            Some(branch) => repo.branch_commit(branch).await?,
            None => None,
        };
        let commit = match work {
            Some(commit) => commit,
            None => repo
                .commit_of("HEAD")
                .await?
                .ok_or("the repository has no commit yet")?,
        };
        let git = site.git();
        git.exclude_worktrees(&site.repository).await?;
        let made_at = commit
            .get(..NAMED_COMMIT)
            .ok_or("the commit is not whole")?;
        let name = format!("{SPARE}{made_at}-{}", token(""));
        let place = guest(&worktree_path(&site.repository, &name))?;
        let workers = format!("checkout.workers={CHECKOUT_WORKERS}");
        let add = [
            "-c", &workers, "-c", NO_HOOKS, "worktree", "add", "--quiet", "--detach", &place,
            &commit,
        ];
        let ran = git
            .run_with(&site.repository, &add, plain(), WORKTREE_LIMIT)
            .await;
        let problem = match ran {
            Ok(ran) if ran.code == Some(0) => None,
            Ok(ran) => Some(failed("git worktree add", &ran)),
            Err(problem) => Some(problem.into_text()),
        };
        if let Some(problem) = problem {
            let remove = ["worktree", "remove", "--force", "--force", &place];
            let _ = git
                .run_within(&site.repository, &remove, WORKTREE_LIMIT)
                .await;
            return Err(problem);
        }
        self.relink(site, &place).await?;
        tracing::info!(goal = goal.id, "made a spare worktree");
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spare_is_as_made_only_at_the_commit_in_its_name() {
        let spare = Path::new("/r/.claude/worktrees/cm-spare-0123456789ab-ffeeddccbbaa");
        assert!(is_as_made(
            spare,
            Some("0123456789abcdef0123456789abcdef01234567")
        ));
        assert!(!is_as_made(
            spare,
            Some("1123456789abcdef0123456789abcdef01234567")
        ));
        assert!(!is_as_made(spare, None));
        assert!(!is_as_made(
            Path::new("/r/.claude/worktrees/cm-a-t0001"),
            Some("0123")
        ));
    }
}
