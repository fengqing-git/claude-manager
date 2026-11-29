//! `team.report`: the helper's whole report and what its branch holds. The branch is read
//! again while the helper's Linux runs, or in the main account's Linux when nothing was kept
//! of it; otherwise what was kept when the last run ended is returned. No account is started
//! for this.

use cm_proto::TeamJobReport;

use super::Team;
use super::git::Git;
use super::jobs::Refusal;

impl Team {
    pub(super) async fn full_report(&self, id: &str) -> Result<TeamJobReport, Refusal> {
        let (leader, helper, branch, worktree, base, is_cleaned, kept, repository) = {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            (
                entry.job.leader,
                entry.job.helper,
                entry.job.branch.clone(),
                entry.job.worktree.clone(),
                entry.base.clone(),
                entry.job.cleaned,
                entry.outcome.clone(),
                entry.repository(),
            )
        };
        let report = self.report(id).await.unwrap_or_default();
        let is_base_known =
            matches!(base.len(), 40 | 64) && base.bytes().all(|byte| byte.is_ascii_hexdigit());
        let mut outcome = kept;
        // The Linux that made the worktree reads it (the helper account's, or the main
        // account's for an agent); the main account's sees the same repository, so it can list
        // the branch's files too. Neither is started for this.
        let owner = helper.unwrap_or(leader);
        let reader = [owner, leader]
            .into_iter()
            .find(|account| self.linux.running_since(*account).is_some());
        let has_files = outcome.as_ref().is_some_and(|kept| !kept.files.is_empty());
        let is_worth_reading = reader == Some(owner) || !has_files;
        if let (Some(account), true, true) = (reader, is_base_known, is_worth_reading) {
            let git = Git {
                linux: self.linux.as_ref(),
                account,
                origin: format!("team:{id}"),
            };
            let worktree = std::path::PathBuf::from(worktree);
            let cwd = if is_cleaned {
                repository.unwrap_or(worktree)
            } else {
                worktree
            };
            if let Ok(fresh) = git.outcome(&cwd, &base, &branch, !is_cleaned).await {
                // Kept for when neither runs.
                if let Some(entry) = self.board().get_mut(id) {
                    entry.outcome = Some(fresh.clone());
                    entry.job.changed_files = fresh.changed_files;
                }
                self.save(id).await;
                self.handoff_after_run(id, None).await;
                outcome = Some(fresh);
            }
        }
        let outcome = outcome.unwrap_or_default();
        Ok(TeamJobReport {
            job: id.to_owned(),
            report,
            diff_stat: outcome.diff_stat,
            commits: outcome.commits,
            uncommitted: outcome.uncommitted,
            files: outcome.files,
        })
    }
}
