//! Making a task's worktree and taking away one git did not finish, for `worktrees.rs`.

use std::path::Path;
use std::time::Duration;

use super::{Git, Unran, failed};

/// Git processes that create a new worktree's files at once (`checkout.workers`). Through the
/// shared folder each file takes a round trip to the Mac, so files made side by side finish
/// sooner: measured on a throwaway Linux (4 processors) with a 7,288-file repository, 3.7 s with
/// one, 2.3 s with 4, 1.7 s with 8, 1.6 s with 16. Eight leave room for a second worktree
/// made at once (`worktrees::MAX_MAKING`) within the 16 workers of the shared-folder device.
pub(in crate::team) const CHECKOUT_WORKERS: u32 = 8;

/// A worktree as `git worktree list --porcelain` lists it.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::team) struct Listed {
    pub(in crate::team) branch: Option<String>,
    /// Git locks a worktree while `worktree add` makes it; one still locked was never
    /// finished (Claude Manager never locks a task's worktree itself).
    pub(in crate::team) is_locked: bool,
}

impl Git<'_> {
    /// `git worktree add`, given at most `limit`: through a shared folder a large repository
    /// takes minutes.
    pub(in crate::team) async fn add_worktree(
        &self,
        repository: &Path,
        branch: &str,
        worktree: &str,
        commit: &str,
        limit: Duration,
    ) -> Result<(), Unran> {
        let workers = format!("checkout.workers={CHECKOUT_WORKERS}");
        let argv = [
            "git", "-c", &workers, "worktree", "add", "--quiet", "-b", branch, worktree, commit,
        ];
        let ran = self.exec_within(repository, &argv, limit).await?;
        if ran.code == Some(0) {
            Ok(())
        } else {
            Err(Unran::Failed(failed("git worktree add", &ran)))
        }
    }

    /// Takes away what a `git worktree add` that was stopped part way left: the worktree,
    /// and its branch while it still points at `commit` (it holds no work then). What is
    /// already gone is fine; only taking too long is said. Never `git worktree prune`: Linux
    /// does not see the user's own worktrees outside the shared folders, and would drop them.
    pub(in crate::team) async fn remove_unfinished(
        &self,
        repository: &Path,
        branch: &str,
        worktree: &str,
        commit: &str,
        limit: Duration,
    ) -> Result<(), String> {
        let argv = ["git", "worktree", "remove", "--force", "--force", worktree];
        if let Err(Unran::TooSlow(problem)) = self.exec_within(repository, &argv, limit).await {
            return Err(problem);
        }
        let head = format!("refs/heads/{branch}");
        let _ = self
            .run(repository, &["update-ref", "-d", &head, commit])
            .await;
        Ok(())
    }

    /// The worktree git has at `worktree` (a Linux path), if it has one there.
    pub(in crate::team) async fn listed_worktree(
        &self,
        repository: &Path,
        worktree: &str,
    ) -> Option<Listed> {
        let ran = self
            .run(repository, &["worktree", "list", "--porcelain"])
            .await
            .ok()
            .filter(|ran| ran.code == Some(0))?;
        listed_at(&ran.stdout, worktree)
    }
}

/// In `git worktree list --porcelain`, the worktree at `worktree`.
fn listed_at(listing: &str, worktree: &str) -> Option<Listed> {
    listing.split("\n\n").find_map(|block| {
        let mut lines = block.lines();
        let path = lines.next()?.strip_prefix("worktree ")?;
        if path.trim_end_matches('/') != worktree.trim_end_matches('/') {
            return None;
        }
        let mut listed = Listed {
            branch: None,
            is_locked: false,
        };
        for line in lines {
            if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                listed.branch = Some(branch.to_owned());
            } else if line == "locked" || line.starts_with("locked ") {
                listed.is_locked = true;
            }
        }
        Some(listed)
    })
}
