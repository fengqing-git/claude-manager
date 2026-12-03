//! Stopping an account from a phone (remote.md, 啟動與停止): only while what it ends is what the
//! phone showed. The conversations are counted first; the account's sessions are counted again
//! by its actor in the same step as it begins to stop, so a conversation or terminal that opens
//! meanwhile is either counted (and nothing stops) or refused because the account is stopping.
//! The stop is the desktop's own: the account's browser closes first, its sessions are told
//! the account is stopping, and its conversations end as they do for a stop at the computer.

use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, InstanceState, NoticeCode};
use cm_remote::api::{AccountWork, StopSeen};

use crate::browser::CloseCause;
use crate::daemon::Daemon;

/// How long the answer waits for the account to show it is stopping.
const SHOWN_STOPPING: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stopped {
    /// The stop began; it goes on after the answer.
    Began,
    /// It was not running.
    Already,
    /// What a stop would end is not what the phone showed; nothing stopped.
    Changed(AccountWork),
}

pub(super) async fn stop(
    daemon: &Arc<Daemon>,
    account: InstanceId,
    seen: StopSeen,
) -> Result<Stopped, ApiError> {
    let handle = daemon
        .instances
        .get(account)
        .ok_or_else(|| ApiError::not_found("account", account.to_string()))?;
    let status = handle.status();
    if !status.state.is_active() {
        return Ok(Stopped::Already);
    }
    let now = work_now(daemon, account, status.sessions);
    if (now.conversations, now.sessions) != (seen.conversations, seen.sessions) {
        return Ok(Stopped::Changed(now));
    }
    let lock = daemon.instance_update_lock(account);
    let guard = lock.lock_owned().await;
    daemon
        .browsers
        .close(account, CloseCause::AccountStopped)
        .await?;
    let conversations = daemon.chat_hosts.work_of(account).conversations;
    if conversations != seen.conversations {
        return Ok(Stopped::Changed(work_now(
            daemon,
            account,
            handle.status().sessions,
        )));
    }
    let mut shown = handle.watch_status();
    match handle
        .stop_if_sessions(seen.sessions, NoticeCode::InstanceStopping)
        .await?
    {
        Err(open) => Ok(Stopped::Changed(work_now(daemon, account, open))),
        Ok(done) => {
            // A page that waited for its Google Chrome would start it again.
            daemon.desktop.forget(account);
            tracing::info!(%account, "a phone stopped an account");
            tokio::spawn(async move {
                let _ = done.await;
                drop(guard);
            });
            let _ = tokio::time::timeout(
                SHOWN_STOPPING,
                shown.wait_for(|status| !matches!(status.state, InstanceState::Running)),
            )
            .await;
            Ok(Stopped::Began)
        }
    }
}

fn work_now(daemon: &Daemon, account: InstanceId, sessions: u32) -> AccountWork {
    let hosts = daemon.chat_hosts.work_of(account);
    AccountWork {
        conversations: hosts.conversations,
        working: hosts.working,
        waiting: hosts.waiting,
        sessions,
    }
}
