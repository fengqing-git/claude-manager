//! Shared folders the last update of the shares left out because they failed their check (a
//! disk that mounts after Linux started, a network volume that dropped and came back) are
//! looked at again while Linux runs. Once one passes, the shares are applied again, so the
//! folder reaches Linux without a restart. A folder that stays missing costs one check each
//! time and nothing else.

use std::sync::Arc;
use std::time::Duration;

use crate::error::chain;
use crate::folder_checks::{FOLDER_CHECK_TIMEOUT, check_each};
use crate::machine::Machine;
use crate::prepare;
use crate::project_path;
use crate::runtime::Inner;
use crate::spec::Project;

/// How often the missing folders are looked at again.
const RECHECK: Duration = Duration::from_secs(5);

pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks.run_until_cancelled(follow(&inner, &machine)).await;
    });
}

async fn follow(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    let mut tick = tokio::time::interval(RECHECK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let missing = machine.missing_projects();
        if missing.is_empty() || !is_any_back(inner, missing).await {
            continue;
        }
        tracing::info!(instance = %inner.spec.id, "a missing shared folder is back; applying the shared folders again");
        if let Err(error) = prepare::apply_shares(inner, machine).await {
            inner.warn(format!(
                "shared folders are not fully mounted: {}",
                chain(&error)
            ));
        }
    }
}

async fn is_any_back(inner: &Inner, missing: Vec<Project>) -> bool {
    let rules = Arc::new(inner.rules.clone());
    check_each(missing, FOLDER_CHECK_TIMEOUT, move |project| {
        project_path::verify_project(&project, &rules)
    })
    .await
    .iter()
    .any(Result::is_ok)
}
