//! The sign-in's background work while the daemon runs: syncing with the server every 30
//! minutes (every minute while it can't be reached) and reading the profile alone every five,
//! saving a renewed sign-in the secret store refused, and stopping the accounts that run once
//! nobody is signed in any more (signed out here, or the server ended the session).

use std::collections::HashSet;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ApiError, Event, InstanceState, Notice, NoticeCode};
use tokio::time::Instant;

use super::service::Remote;
use crate::daemon::Daemon;

/// Follows the sign-in until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    if daemon.auth.remote.is_none() {
        return;
    }
    tokio::spawn(run(Arc::clone(daemon)));
}

async fn run(daemon: Arc<Daemon>) {
    let Some(remote) = daemon.auth.remote.as_ref() else {
        return;
    };
    let intervals = remote.intervals;
    let mut wakeups = remote.wakeups.subscribe();
    let mut changes = remote.changes.subscribe();
    let mut ticks = tokio::time::interval(intervals.tick);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut next_sync = Instant::now();
    let reads_profile = intervals.profile < intervals.refresh;
    let mut next_profile = Instant::now() + intervals.profile;
    let mut stopping = HashSet::new();
    loop {
        tokio::select! {
            () = daemon.shutdown.cancelled() => return,
            () = tokio::time::sleep_until(next_sync) => {
                let reached = remote.sync().await;
                next_sync = Instant::now() + if reached { intervals.refresh } else { intervals.retry };
                next_profile = Instant::now() + intervals.profile;
            }
            () = tokio::time::sleep_until(next_profile), if reads_profile => {
                remote.refresh_profile().await;
                next_profile = Instant::now() + intervals.profile;
            }
            changed = wakeups.changed() => {
                if changed.is_err() {
                    return;
                }
                next_sync = Instant::now();
            }
            changed = changes.changed() => if changed.is_err() {
                return;
            },
            _ = ticks.tick() => {
                remote.retry_saving().await;
                remote.publish();
            }
        }
        enforce(&daemon, remote, &mut stopping).await;
    }
}

/// Stops every running account once nobody is signed in; `stopping` holds those asked to.
async fn enforce(daemon: &Arc<Daemon>, remote: &Remote, stopping: &mut HashSet<InstanceId>) {
    let mut running = Vec::new();
    for (id, handle) in daemon.instances.all_with_ids() {
        let browser_active = daemon.browsers.is_active(id).await;
        if !browser_active
            && !matches!(
                handle.status().state,
                InstanceState::Starting { .. } | InstanceState::Running
            )
        {
            continue;
        }
        running.push(id);
        let Err(why) = remote.permit() else {
            stopping.remove(&id);
            continue;
        };
        // Asked once; again only for a browser left open after the account stopped.
        if stopping.contains(&id) && !(browser_active && !handle.status().state.is_active()) {
            continue;
        }
        if stopping.insert(id) {
            notify(daemon, id, &why);
        }
        tracing::warn!(instance = %id, code = %why.code, "stopping an account: nobody is signed in");
        let daemon = Arc::clone(daemon);
        tokio::spawn(async move {
            let lock = daemon.instance_update_lock(id);
            let _guard = lock.lock().await;
            if daemon
                .auth
                .remote
                .as_ref()
                .is_some_and(|remote| remote.permit().is_ok())
            {
                return;
            }
            let _ = daemon
                .browsers
                .close(id, crate::browser::CloseCause::AccessEnded)
                .await;
            let _ = handle.stop_because(false, NoticeCode::AccessEnded).await;
        });
    }
    stopping.retain(|id| running.contains(id));
}

fn notify(daemon: &Daemon, id: InstanceId, why: &ApiError) {
    let mut notice = Notice::new(NoticeCode::AccessEnded, Some(id));
    notice
        .params
        .insert("reason".to_owned(), why.code.as_str().to_owned());
    daemon.events.publish(Event::Notice(notice));
}
