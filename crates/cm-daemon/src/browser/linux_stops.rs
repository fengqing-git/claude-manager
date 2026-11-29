//! Closes an account's browser once its Linux stopped without being asked to, as an asked-for
//! stop does before it stops Linux.
//!
//! Each close runs on its own task, so the account's actor never waits for it. It takes no
//! account lock either: a stop holds that lock while it waits for the actor, and an open
//! holds it while it prepares, which would get its new window closed right after launch.
//! The browsers' own per-account lock still orders the close with opens and other closes.

use std::sync::Arc;

use cm_model::InstanceId;
use tokio::sync::mpsc;

use crate::daemon::Daemon;

pub(crate) fn close_after_linux_stops(
    daemon: &Arc<Daemon>,
    mut stopped: mpsc::UnboundedReceiver<InstanceId>,
) {
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        while let Some(id) = stopped.recv().await {
            let Some(daemon) = daemon.upgrade() else {
                break;
            };
            tokio::spawn(async move {
                if let Err(error) = daemon
                    .browsers
                    .close(id, super::CloseCause::LinuxStopped)
                    .await
                {
                    tracing::warn!(instance = %id, code = %error.code, "could not close the browser of an account whose Linux stopped");
                }
            });
        }
    });
}
