//! Google Chrome as the browser of an account's Linux (`InstanceSpec::guest_browser`): the
//! wiring that makes everything there open web pages in it (`wiring`), and when Chrome itself
//! gets installed (`desktop::chrome`). Without the setting, a boot only removes wiring the disk
//! may have brought along.
//!
//! - Every boot writes the wiring before anything else runs.
//! - First-time setup installs Chrome as a step of its own; a failure only warns.
//! - Later boots install it in the background when it is missing.
//! - `install_desktop` repairs it whenever its window is asked for.

mod wiring;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use cm_guest::GuestClient;

use crate::error::{InstanceError, Result, chain};
use crate::machine::Machine;
use crate::runtime::Inner;

/// Keeps `enabled` for later boots and applies it to a Linux that is ready.
pub(crate) async fn set(inner: &Arc<Inner>, enabled: bool) -> Result<()> {
    let _turn = inner.wiring_lock.lock().await;
    inner.settings.lock().guest_browser = enabled;
    let Ok(machine) = inner.ready_machine() else {
        return Ok(());
    };
    let client = machine.connected_client().await?;
    wiring::write(&client, enabled).await?;
    machine.is_browser_wired.store(enabled, Ordering::Release);
    Ok(())
}

/// Writes the wiring when the setting is on and this boot has not yet. Without the setting,
/// wiring that came with the disk is removed.
pub(crate) async fn wire(inner: &Inner, machine: &Machine, client: &GuestClient) {
    let _turn = inner.wiring_lock.lock().await;
    let is_wanted = inner.settings.lock().guest_browser;
    if !is_wanted {
        if let Err(error) = wiring::remove_leftover(client).await {
            inner.warn(format!(
                "cannot remove Google Chrome's wiring from Linux: {}",
                chain(&error)
            ));
        }
        return;
    }
    if machine.is_browser_wired.load(Ordering::Acquire) {
        return;
    }
    match wiring::write(client, true).await {
        Ok(()) => machine.is_browser_wired.store(true, Ordering::Release),
        Err(error) => inner.warn(format!(
            "cannot make Google Chrome the browser of Linux: {}",
            chain(&error)
        )),
    }
}

/// After a boot: the wiring, should the setting have come on while Linux was starting, and
/// Chrome when a Linux that was set up before has none. A new Linux gets it from its setup.
pub(crate) fn spawn(inner: &Arc<Inner>, machine: &Arc<Machine>) {
    if !inner.settings.lock().guest_browser {
        return;
    }
    let inner = Arc::clone(inner);
    let machine = Arc::clone(machine);
    tokio::spawn(async move {
        let tasks = machine.tasks.clone();
        tasks.run_until_cancelled(keep(&inner, &machine)).await;
    });
}

async fn keep(inner: &Arc<Inner>, machine: &Machine) {
    match machine.connected_client().await {
        Ok(client) => wire(inner, machine, &client).await,
        Err(error) => {
            tracing::debug!(instance = %inner.spec.id, error = %chain(&error), "cannot reach Linux for its browser");
            return;
        }
    }
    if !machine.was_set_up.load(Ordering::Acquire) {
        return;
    }
    warn_on_failure(inner, crate::desktop::keep_chrome_installed(inner).await);
}

/// First-time setup's Chrome step. Setup goes on whether or not it succeeds.
pub(crate) async fn install_during_setup(inner: &Arc<Inner>) {
    warn_on_failure(inner, crate::desktop::install_chrome_in_setup(inner).await);
}

/// A later boot, or opening Chrome, tries again.
fn warn_on_failure(inner: &Inner, result: Result<()>) {
    match result {
        // Linux stopping under it is no news.
        Ok(()) | Err(InstanceError::NotRunning | InstanceError::ShutDown) => {}
        Err(error) => inner.warn(format!("cannot install Google Chrome: {}", chain(&error))),
    }
}
