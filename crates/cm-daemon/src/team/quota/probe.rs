//! Asking an account's Claude Code how much usage it has left while it runs no task: `claude
//! -p /usage`, a command Claude Code answers itself, in the daemon's own session in the
//! account's Linux (never counted as activity, so it keeps no Linux awake). Only for accounts
//! a main account could give waiting work to, only while their Linux already runs, and at
//! most every ten minutes: a run's own `rate_limit_event` lines say the rest.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::Semaphore;

use super::super::Team;
use super::super::orders;
use super::readings;

/// A reading older than this is read again before the account gets work.
const STALE_AFTER: SignedDuration = SignedDuration::from_mins(10);
/// How often the accounts are looked at.
const TICK: Duration = Duration::from_secs(60);
/// Accounts asked at once.
const AT_ONCE: usize = 2;

/// What runs in Linux: no session kept, no MCP servers started.
pub(crate) fn usage_command() -> Vec<String> {
    [
        "claude",
        "-p",
        "/usage",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--strict-mcp-config",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// When each account was last asked, so that a failing one is not asked every minute.
#[derive(Debug, Default)]
pub(in crate::team) struct Probes {
    asked: HashMap<InstanceId, Timestamp>,
}

impl Team {
    /// Asks the accounts that need it, every minute, until the daemon stops.
    pub(crate) fn start_quota_probes(self: &Arc<Self>) {
        let team = Arc::clone(self);
        let permits = Arc::new(Semaphore::new(AT_ONCE));
        tokio::spawn(async move {
            loop {
                if team.is_closing() {
                    return;
                }
                for account in team.accounts_to_ask(Timestamp::now()).await {
                    let Ok(permit) = Arc::clone(&permits).acquire_owned().await else {
                        return;
                    };
                    let team = Arc::clone(&team);
                    tokio::spawn(async move {
                        team.ask_usage(account).await;
                        drop(permit);
                    });
                }
                tokio::time::sleep(TICK).await;
            }
        });
    }

    /// Accounts a main account with waiting work lists, whose Linux runs, that run no task,
    /// and whose reading is stale; each is marked asked.
    pub(in crate::team) async fn accounts_to_ask(&self, now: Timestamp) -> Vec<InstanceId> {
        let leaders: BTreeSet<InstanceId> = self
            .board()
            .entries()
            .filter(|entry| orders::is_waiting(entry.job.state))
            .map(|entry| entry.job.leader)
            .collect();
        let mut listed = BTreeSet::new();
        for leader in leaders {
            if let Ok(settings) = self.settings(leader).await
                && settings.enabled
                && settings.factory_running
            {
                listed.extend(settings.helpers);
            }
        }
        let mut due = Vec::new();
        let mut probes = self.probes.lock().unwrap_or_else(PoisonError::into_inner);
        for account in listed {
            let is_fresh = self
                .quota
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .last_observed(account)
                .is_some_and(|at| at + STALE_AFTER > now);
            let was_asked = probes
                .asked
                .get(&account)
                .is_some_and(|at| *at + STALE_AFTER > now);
            if is_fresh
                || was_asked
                || self.linux.running_since(account).is_none()
                || self.board().active_helped_by(account) > 0
            {
                continue;
            }
            probes.asked.insert(account, now);
            due.push(account);
        }
        due
    }

    /// Reads `account`'s usage report and keeps what it says; a report that cannot be read
    /// is left for the next time.
    pub(in crate::team) async fn ask_usage(&self, account: InstanceId) {
        let output = match self.linux.read_usage(account).await {
            Ok(output) => output,
            Err(problem) => {
                tracing::debug!(%account, %problem, "an account's usage could not be read");
                return;
            }
        };
        let now = Timestamp::now();
        let found: Vec<(String, super::Reading)> = output
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
            .flat_map(|line| readings::from_usage_report(&line, now))
            .collect();
        if found.is_empty() {
            tracing::debug!(%account, "an account's usage report named no window");
            return;
        }
        self.observe_quota(account, found).await;
    }
}
