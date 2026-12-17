//! What goes on beside one granted session until it is over: its record is written as it
//! changes, and it ends when its time is up, its plugin's run has ended or no window of the app
//! is left to show it.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::PluginGrantEnd;
use cm_store::PluginGrantRow;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Grants;
use super::ports::Ports;
use super::state::Now;

/// How often it looks, at least: a computer that slept past the end wakes to the session, and
/// what the session was refused gets into its record.
const LOOK: Duration = Duration::from_secs(15);

pub(super) async fn keep(
    grants: Arc<Grants>,
    ports: Arc<dyn Ports>,
    id: Uuid,
    ended: CancellationToken,
    records: watch::Receiver<PluginGrantRow>,
) {
    let changes = records.clone();
    // Beside each other: a slow disk does not keep a session going.
    tokio::join!(
        record(ports.as_ref(), records),
        look_after(&grants, ports.windows(), id, ended, changes),
    );
}

/// Writes the record down as it changes, until it says that the session is over.
async fn record(ports: &dyn Ports, mut records: watch::Receiver<PluginGrantRow>) {
    // As it was asked for.
    records.mark_changed();
    while records.changed().await.is_ok() {
        let row = records.borrow_and_update().clone();
        let is_over = row.ended.is_some();
        ports.save(row).await;
        if is_over {
            return;
        }
    }
}

async fn look_after(
    grants: &Grants,
    mut windows: watch::Receiver<usize>,
    id: Uuid,
    ended: CancellationToken,
    mut changes: watch::Receiver<PluginGrantRow>,
) {
    loop {
        let is_shown = *windows.borrow_and_update() > 0;
        let Some(again) = grants.look(id, is_shown) else {
            return;
        };
        tokio::select! {
            () = ended.cancelled() => grants.run_ended(id),
            Ok(()) = windows.changed() => {}
            // The person allowed it, or it is over.
            Ok(()) = changes.changed() => {}
            () = tokio::time::sleep_until(again) => {}
        }
    }
}

impl Grants {
    /// Looks after the session `id`, which a window of the app shows or none does; answers when
    /// to do it again, or `None` once it is over.
    fn look(&self, id: Uuid, is_shown: bool) -> Option<Instant> {
        let now = Now::read();
        let mut state = self.at(now);
        let open = state.open_with(id)?;
        open.shown(is_shown, now);
        open.write();
        Some(open.next_look(LOOK, now))
    }

    /// The run of the plugin that asked for the session `id` has ended.
    fn run_ended(&self, id: Uuid) {
        let mut state = self.lock();
        if state.open_with(id).is_some() {
            self.finish(&mut state, PluginGrantEnd::PluginStopped);
        }
    }
}
