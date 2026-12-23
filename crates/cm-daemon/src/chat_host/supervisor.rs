//! A live host's clocks: the idle rule, and closing the bridge a while after `claude` ended
//! with nobody watching.
//!
//! The idle rule, as decided: a conversation with a window attached, at work, or waiting for an
//! answer keeps its programs, and so its account. Once nothing of that holds for the account's
//! idle-stop time, its programs end (it can be resumed later), and the account's own idle stop
//! goes on from there. One a plugin started and still has is not idle: it ends with the plugin's
//! program, and follows the rule once the person takes it over or goes on with it later.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use super::host::Host;
use super::store;

/// How long the bridge outlives `claude` while no window watches.
pub(crate) const BRIDGE_GRACE: Duration = Duration::from_secs(30);

/// Follows `host` until it ends, then saves when that was. `idle_unit` is what one minute of
/// the idle-stop preference lasts; `root` is where records are kept.
pub(crate) async fn supervise(host: Arc<Host>, idle_unit: Duration, root: PathBuf) {
    let mut preferences = host.preferences.clone();
    let mut is_following_preferences = true;
    loop {
        let minutes = preferences.borrow_and_update().idle_stop_minutes;
        let idle_limit = (minutes > 0).then(|| idle_unit * minutes);
        let changed = host.changed.notified();
        let clocks = {
            let state = host.lock();
            if state.is_removed {
                return;
            }
            state.ended.is_none().then(|| {
                let idle_at = state
                    .idle_since
                    .zip(idle_limit)
                    .map(|(since, limit)| since + limit);
                let close_at = state.terminal_exited_at.map(|exited| exited + BRIDGE_GRACE);
                (idle_at, close_at)
            })
        };
        let Some((idle_at, close_at)) = clocks else {
            save_ended(&host, root).await;
            return;
        };
        tokio::select! {
            () = changed => {}
            () = sleep_until(idle_at) => {
                if let Some(limit) = idle_limit {
                    host.end_idle(limit);
                }
            }
            () = sleep_until(close_at) => host.close_bridge(BRIDGE_GRACE),
            result = preferences.changed(), if is_following_preferences => {
                is_following_preferences = result.is_ok();
            }
        }
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Saves an ended host, so that when it ended survives a restart.
async fn save_ended(host: &Host, root: PathBuf) {
    let _saving = host.saving.lock().await;
    let saved = {
        let state = host.lock();
        if state.is_removed {
            return;
        }
        host.saved(&state)
    };
    let id = saved.id.clone();
    let written = tokio::task::spawn_blocking(move || store::save(&root, &saved)).await;
    if !matches!(written, Ok(Ok(()))) {
        tracing::warn!(host = %id, "could not note when a chat ended");
    }
}
