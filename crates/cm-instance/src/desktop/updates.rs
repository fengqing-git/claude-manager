//! The once-a-day updates of Claude Desktop and Google Chrome: in the background after a boot
//! of a Linux that is set up, or once first-time setup is done, never while a window waits, and
//! Google Chrome's also for as long as Linux runs (`chrome::keep_updated`). One at a time, as
//! they share apt.
//!
//! Google Chrome is downloaded and installed also while it is open: the open one keeps the
//! files it runs from and offers to relaunch by itself. Claude Desktop was never tried like
//! that: its script only downloads while a session holds its lock (`cm-desktop-session`); the
//! download then waits in apt's cache, and the update runs again as soon as its last session
//! ends (`desktop::open_session`).
//!
//! An opening that has to install something stops the update its own app's scope runs, and
//! every update when it needs apt; no such update starts until it is done. Google Chrome's
//! waits for an update that is replacing Chrome's files instead (`chrome::settled_status`). An
//! update that fails is not tried again for a day.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use cm_model::DesktopApp;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::install::{self, Job, Ran, Target};
use super::{UPDATE_INTERVAL, flight};
use crate::error::{InstanceError, Result, chain};
use crate::runtime::Inner;

#[derive(Default)]
pub(crate) struct Updates {
    /// Updates that run or wait for apt.
    running: Vec<Running>,
    next: u64,
    /// Openings that install something, and whether they need apt.
    openings: Vec<(DesktopApp, bool)>,
    failed: HashMap<DesktopApp, Instant>,
    /// The tasks of the Linux in which a newer Chrome is looked for (`chrome::keep_updated`).
    looked_after: Option<CancellationToken>,
}

struct Running {
    id: u64,
    app: DesktopApp,
    given_way: CancellationToken,
    /// Cancelled once it is over, however it ended.
    over: CancellationToken,
}

impl Updates {
    fn is_held_back(&self, app: DesktopApp) -> bool {
        self.openings
            .iter()
            .any(|&(opening, needs_apt)| opening == app || needs_apt)
    }

    /// Whether nobody looks for a newer Chrome in the Linux of `tasks` yet, which the caller
    /// then does. Asked at each boot, and again when that boot still had something to install.
    pub(super) fn starts_looking(&mut self, tasks: &CancellationToken) -> bool {
        let current = self.looked_after.as_ref();
        if current.is_some_and(|current| !current.is_cancelled()) {
            return false;
        }
        self.looked_after = Some(tasks.clone());
        true
    }
}

/// An update in `Updates::running` until dropped, also when Linux stopping drops it.
struct Registered<'a> {
    inner: &'a Inner,
    id: u64,
    _over: DropGuard,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        self.inner
            .updates
            .lock()
            .running
            .retain(|running| running.id != self.id);
    }
}

/// Whether `app`'s update failed within the last day.
pub(super) fn failed_lately(inner: &Inner, app: DesktopApp) -> bool {
    inner
        .updates
        .lock()
        .failed
        .get(&app)
        .is_some_and(|at| at.elapsed() < UPDATE_INTERVAL)
}

/// Whether `app`'s update runs or waits for apt.
pub(super) fn is_running(inner: &Inner, app: DesktopApp) -> bool {
    let updates = inner.updates.lock();
    updates.running.iter().any(|running| running.app == app)
}

/// Waits for `app`'s update to be over, if one runs, at most `limit`.
pub(super) async fn wait_until_over(inner: &Inner, app: DesktopApp, limit: Duration) {
    let over = {
        let updates = inner.updates.lock();
        let mut running = updates.running.iter();
        running
            .find(|running| running.app == app)
            .map(|running| running.over.clone())
    };
    if let Some(over) = over {
        let _ = tokio::time::timeout(limit, over.cancelled()).await;
    }
}

/// An opening of `app` that installs something: it ends the updates it would wait for, and
/// keeps them from starting until it is dropped.
pub(super) struct Opening<'a> {
    inner: &'a Inner,
    app: DesktopApp,
    needs_apt: bool,
}

impl<'a> Opening<'a> {
    pub(super) fn begin(inner: &'a Inner, app: DesktopApp, needs_apt: bool) -> Self {
        let mut updates = inner.updates.lock();
        updates.openings.push((app, needs_apt));
        updates.running.retain(|running| {
            let gives_way = running.app == app || needs_apt;
            if gives_way {
                running.given_way.cancel();
            }
            !gives_way
        });
        Self {
            inner,
            app,
            needs_apt,
        }
    }
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut updates = self.inner.updates.lock();
        let mine = (self.app, self.needs_apt);
        if let Some(index) = updates.openings.iter().position(|opening| *opening == mine) {
            updates.openings.swap_remove(index);
        }
    }
}

/// Runs `script`, `app`'s update, once first-time setup and any other apt of ours are done.
/// Failures are kept for [`failed_lately`] and warned of; an opening that stops it, or Linux
/// stopping, is no failure. When open sessions hold the app's lock, what was downloaded waits
/// for the last of them to end (`desktop::open_session`), unless that happened meanwhile: then
/// the update runs once more at once.
pub(super) async fn run(inner: &Arc<Inner>, app: DesktopApp, script: &str) -> Result<()> {
    let name = install::name(app);
    let given_way = CancellationToken::new();
    let _running = {
        let mut updates = inner.updates.lock();
        let is_running = updates.running.iter().any(|running| running.app == app);
        if is_running || updates.is_held_back(app) {
            tracing::debug!(instance = %inner.spec.id, is_running, "{name}'s update waits for another time");
            return Ok(());
        }
        updates.next += 1;
        let id = updates.next;
        let over = CancellationToken::new();
        updates.running.push(Running {
            id,
            app,
            given_way: given_way.clone(),
            over: over.clone(),
        });
        Registered {
            inner,
            id,
            _over: over.drop_guard(),
        }
    };
    let updating = async {
        flight::wait_for_provisioning(inner).await?;
        let _apt = inner.apt_turn.lock().await;
        // Linux stays up while apt works.
        let _hold = inner.activity.hold();
        let mut ran = run_once(inner, app, script).await?;
        if ran == Ran::Pending && !is_open(inner, app) {
            ran = run_once(inner, app, script).await?;
        }
        Ok(ran)
    };
    let result = tokio::select! {
        result = updating => result,
        () = given_way.cancelled() => {
            tracing::info!(instance = %inner.spec.id, "{name}'s update gave way to its opening");
            return Ok(());
        }
    };
    match result {
        Ok(Ran::Done) => {
            inner.updates.lock().failed.remove(&app);
            tracing::info!(instance = %inner.spec.id, "looked for a newer {name} and installed it if there was one");
        }
        Ok(Ran::Pending) => {
            inner.updates.lock().failed.remove(&app);
            tracing::info!(instance = %inner.spec.id, "looked for a newer {name} while it was open; what was downloaded installs once it is closed");
        }
        // Linux stopping under it is no failure.
        Err(InstanceError::NotRunning | InstanceError::ShutDown) => {}
        Err(_) if inner.ready_machine().is_err() => {}
        Err(error) => {
            inner.updates.lock().failed.insert(app, Instant::now());
            inner.warn(format!("cannot update {name}: {}", chain(&error)));
        }
    }
    Ok(())
}

async fn run_once(inner: &Arc<Inner>, app: DesktopApp, script: &str) -> Result<Ran> {
    install::run(
        inner,
        Target::Background(app),
        script,
        Bytes::new(),
        Job::Update,
    )
    .await
}

fn is_open(inner: &Inner, app: DesktopApp) -> bool {
    inner
        .machine()
        .is_some_and(|machine| machine.desktops.has_open_app(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opening_holds_back_its_own_apps_update_and_every_one_when_it_needs_apt() {
        let mut updates = Updates::default();
        assert!(!updates.is_held_back(DesktopApp::Claude));
        updates.openings.push((DesktopApp::Chrome, false));
        assert!(updates.is_held_back(DesktopApp::Chrome));
        assert!(
            !updates.is_held_back(DesktopApp::Claude),
            "placing Chrome's files leaves Claude Desktop's update alone"
        );
        updates.openings.push((DesktopApp::Chrome, true));
        assert!(updates.is_held_back(DesktopApp::Claude), "apt is shared");
    }

    #[test]
    fn a_newer_chrome_is_looked_for_once_in_each_boot_of_linux() {
        let mut updates = Updates::default();
        let boot = CancellationToken::new();
        assert!(updates.starts_looking(&boot));
        assert!(
            !updates.starts_looking(&boot),
            "the boot still had something to install"
        );
        boot.cancel();
        let next = CancellationToken::new();
        assert!(updates.starts_looking(&next));
        assert!(!updates.starts_looking(&next));
    }
}
