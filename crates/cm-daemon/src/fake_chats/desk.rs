//! Someone at the computer's keyboard, as the simulated runtime counts it for notifications
//! (`remote/push/desk.rs`): while `<folder>/at-desk` exists the keyboard was just used; once it
//! is gone, nobody is there. Whether a window shows the conversation is the app's own
//! `chat.watch`, which the local protocol already has.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::daemon::Daemon;

pub(super) const AT_DESK: &str = "at-desk";
const LOOK: Duration = Duration::from_millis(250);

pub(super) fn follow(daemon: &Arc<Daemon>, folder: &Path) {
    let marker = folder.join(AT_DESK);
    let stopping = daemon.closing.clone();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        let mut was_there = false;
        loop {
            tokio::select! {
                () = stopping.cancelled() => return,
                () = tokio::time::sleep(LOOK) => {}
            }
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            let is_there = marker.exists();
            if is_there {
                daemon.desk_input.simulate(Some(Instant::now()));
            } else if was_there {
                daemon.desk_input.simulate(None);
            }
            was_there = is_there;
        }
    });
}
