//! Where a worktree's HEAD is. A member may have left it on another branch, on none, or in the
//! middle of a merge or a rebase: what it has there is in no branch of the task's, so nothing is
//! merged, committed or removed until it is back.

use std::path::Path;

use super::{LinuxRepos, Site};
use crate::team::git::failed;
use crate::team::worktrees::WORKTREE_LIMIT;

/// What git is in the middle of, by the ref it keeps meanwhile.
const UNDER_WAY: [(&str, &str); 4] = [
    ("MERGE_HEAD", "a merge"),
    ("REBASE_HEAD", "a rebase"),
    ("CHERRY_PICK_HEAD", "a cherry-pick"),
    ("REVERT_HEAD", "a revert"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Head {
    /// On its own branch, with nothing under way.
    Own,
    /// On another branch, or on none, at `commit`.
    Elsewhere {
        branch: Option<String>,
        commit: Option<String>,
    },
    /// In the middle of something.
    Busy(&'static str),
}

impl Head {
    /// Why nothing is done with the worktree, with what to do about it.
    pub(super) fn refused(&self, own: &str) -> Option<String> {
        let ask = "send the task a message to do that, then try again";
        match self {
            Self::Own => None,
            Self::Busy(what) => Some(format!(
                "its worktree is in the middle of {what}, which has to be finished or aborted first: {ask}"
            )),
            Self::Elsewhere { branch, .. } => {
                let at = branch.as_deref().map_or_else(
                    || "on no branch".to_owned(),
                    |branch| format!("on {}", crate::team::stream::clean(branch, 100)),
                );
                Some(format!(
                    "its worktree is {at}, not on its own branch {own}: its commits have to be brought there (git switch {own}, then git merge): {ask}"
                ))
            }
        }
    }
}

impl LinuxRepos {
    pub(super) async fn head(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        own: &str,
    ) -> Result<Head, String> {
        let repo = site.repo(worktree);
        let unmerged = repo
            .run(worktree, &["ls-files", "--unmerged", "-z"], WORKTREE_LIMIT)
            .await?;
        if unmerged.code != Some(0) {
            return Err(failed("git ls-files", &unmerged));
        }
        if !unmerged.stdout.trim_matches('\0').trim().is_empty() {
            return Ok(Head::Busy("a merge whose conflicts are not solved"));
        }
        for (name, what) in UNDER_WAY {
            if repo.commit_of(name).await?.is_some() {
                return Ok(Head::Busy(what));
            }
        }
        let branch = repo.current_branch().await?;
        if branch.as_deref() == Some(own) {
            return Ok(Head::Own);
        }
        Ok(Head::Elsewhere {
            branch,
            commit: repo.commit_of("HEAD").await?,
        })
    }

    /// Refuses unless the worktree is on its own branch with nothing under way.
    pub(super) async fn on_its_branch(
        &self,
        site: &Site<'_>,
        worktree: &Path,
        own: &str,
    ) -> Result<(), String> {
        match self.head(site, worktree, own).await?.refused(own) {
            None => Ok(()),
            Some(refused) => Err(refused),
        }
    }

    /// Whether leaving HEAD where it is for `own` loses no commit.
    pub(super) async fn may_switch(
        &self,
        site: &Site<'_>,
        head: &Head,
        own: &str,
    ) -> Result<bool, String> {
        let Head::Elsewhere { branch, commit } = head else {
            return Ok(false);
        };
        // Another branch keeps its own commits.
        if branch.is_some() {
            return Ok(true);
        }
        let repo = site.here();
        match (commit, repo.branch_commit(own).await?) {
            (Some(at), Some(tip)) => repo.is_ancestor(at, &tip).await,
            (None, _) => Ok(true),
            (Some(_), None) => Ok(false),
        }
    }
}
