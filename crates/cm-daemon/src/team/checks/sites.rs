//! Running a project's checks somewhere other than a task's worktree: a goal's integration
//! branch, for its merge and final checks (`docs/team-dispatch.md`〈任務驗收從允許清單挑〉,
//! part B2, asked for by part A2), and one cell of a goal's acceptance matrix where its platform
//! says (〈驗收矩陣〉, part B3).

use std::path::PathBuf;

use cm_model::InstanceId;
use cm_proto::{MAX_CHECK_RESULT_OUTPUT_BYTES, TeamCheckOutcome, TeamCheckResult, TeamCheckWhen};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::super::Team;
use super::super::board::Wish;
use super::command::{self, Ran};
use super::list::{self, Check};
use super::place::{self, Runner};

/// Where a list of checks runs.
#[derive(Debug, Clone)]
pub(in crate::team) struct CheckSite {
    pub(in crate::team) team: String,
    /// The project whose list is read: the repository folder, a path on this computer.
    pub(in crate::team) folder: String,
    /// The worktree it runs in, a path on this computer.
    pub(in crate::team) worktree: PathBuf,
    /// The account whose Linux runs the `linux` checks and those that name no platform.
    pub(in crate::team) account: InstanceId,
    /// What the Linux session is called in logs (`team:goal:<goal>`).
    pub(in crate::team) origin: String,
    /// The commit checked: the worktree is there.
    pub(in crate::team) commit: String,
}

impl Team {
    /// Runs the project's checks marked `when` at `site`, in the list's order, and stops at the
    /// first that fails or runs out of time. One the site cannot run (a platform this computer
    /// is not) did not run, and the rest go on. For `final`, a project with none marked `final`
    /// runs those marked `task`. Empty when there is nothing to run. `stop` ends the one running
    /// (the daemon stops), which then did not run, and nothing runs after it.
    pub(in crate::team) async fn run_site_checks(
        &self,
        site: &CheckSite,
        when: TeamCheckWhen,
        stop: &CancellationToken,
    ) -> Vec<TeamCheckResult> {
        let checks = list::for_site(&self.project_checks(&site.team, &site.folder).await, when);
        let mut results = Vec::with_capacity(checks.len());
        for check in checks {
            if stop.is_cancelled() {
                break;
            }
            // Where the branch is checked: the git account's Linux, or this computer.
            let runner = place::runner(
                check.platform,
                Runner::Linux(site.account),
                Some(site.account),
            );
            let started_at = Timestamp::now();
            let result = match self
                .check_once(
                    &runner,
                    site.worktree.clone(),
                    &check,
                    site.origin.clone(),
                    stop,
                )
                .await
            {
                Ok(result) => result,
                Err(problem) => {
                    tracing::warn!(check = check.id, "a check could not start");
                    ran_result(
                        &check,
                        Ran::did_not_run(&format!("it could not start: {problem}")),
                        started_at,
                    )
                }
            };
            let has_failed = matches!(
                result.outcome,
                TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut
            );
            results.push(result);
            if has_failed {
                break;
            }
        }
        results
    }

    /// Runs `check` once with `runner` in `worktree` (a path on this computer), until it ends,
    /// runs out of time, or `stop` ends it (it then did not run); what it printed is cut to its
    /// end. Where the runner cannot run it, it did not run; why, when it could not start there.
    pub(in crate::team) async fn check_once(
        &self,
        runner: &Runner,
        worktree: PathBuf,
        check: &Check,
        origin: String,
        stop: &CancellationToken,
    ) -> Result<TeamCheckResult, String> {
        let started_at = Timestamp::now();
        if let Runner::Nowhere(why) = runner {
            return Ok(ran_result(check, Ran::did_not_run(why), started_at));
        }
        let process = self
            .start_check(runner, worktree, check, origin.clone())
            .await?;
        let (wished, mut wish) = watch::channel(Wish::Run);
        let stopping = {
            let stop = stop.clone();
            tokio::spawn(async move {
                stop.cancelled().await;
                let _ = wished.send(Wish::Shutdown);
            })
        };
        let ran = command::follow(process, check.limit, &mut wish).await;
        stopping.abort();
        tracing::info!(
            origin,
            check = check.id,
            outcome = ?ran.outcome,
            "a goal's check ended"
        );
        Ok(ran_result(check, ran, started_at))
    }
}

fn ran_result(check: &Check, ran: Ran, started_at: Timestamp) -> TeamCheckResult {
    TeamCheckResult {
        id: check.id.clone(),
        outcome: ran.outcome,
        exit_code: ran.exit_code,
        output: command::tail(&ran.output, MAX_CHECK_RESULT_OUTPUT_BYTES),
        started_at,
        ended_at: Timestamp::now(),
    }
}
