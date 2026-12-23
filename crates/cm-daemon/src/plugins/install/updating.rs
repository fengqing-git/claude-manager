//! Updates: asking the store for newer releases at the start and every six hours, installing
//! them quietly when auto-update is on (or noting them when it is off), switching over, and
//! going back to the release before when the new one does not start or keeps failing in its
//! first minute. Why the newest release could not be installed is kept until it is, or until a
//! newer one comes out. Switching over ends the session a plugin hosts, so an automatic update
//! waits for it to end.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    ApiError, ErrorCode, PluginGrantEnd, PluginLogLevel, PluginPhase, PluginUpdateFailure,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::adding::blocked;
use super::checks::{self, Installed};
use super::layout::remove_tree;
use super::loaded::Loaded;
use super::ports::RunState;
use super::prepare::{Source, blocking};
use super::release::Release;
use super::service::{Installer, Work, cancelled, guard, io_failed, not_installed, start_failed};
use super::state::{FailedUpdate, Record};

/// How often a release on trial is looked at.
const TRIAL_LOOK: Duration = Duration::from_millis(250);

impl Installer {
    /// Asks the store for each plugin's current release, notes newer ones and whether their
    /// publishers are working on them, and answers the plugins with a newer release. The time
    /// of the check is kept once the store answered about every plugin.
    pub(crate) async fn check_updates(&self) -> Vec<String> {
        let installed: Vec<(String, String)> = self.read(|state| {
            state
                .plugins
                .iter()
                .filter(|record| record.purged.is_none() && record.dev.is_none())
                .map(|record| (record.id.clone(), record.slug.clone()))
                .collect()
        });
        let mut answered = !installed.is_empty();
        let mut found = Vec::new();
        for (id, slug) in installed {
            let (newest, maintenance) = match self.store.package(&slug, None).await {
                Ok(package) if package.document.plugin == id => (
                    Release::new(&package.document.version, package.document.build),
                    false,
                ),
                Ok(_) => continue,
                Err(error) if error.code == ErrorCode::PluginMaintenance => (None, true),
                // The store has nothing to install of it now.
                Err(error)
                    if matches!(
                        error.code,
                        ErrorCode::NotFound | ErrorCode::PluginUnavailable
                    ) =>
                {
                    (None, false)
                }
                Err(error) => {
                    answered = false;
                    tracing::info!(plugin = %id, %error, "could not check for a newer release");
                    continue;
                }
            };
            let newer = self
                .change(|state| {
                    let record = state.record_mut(&id)?;
                    record.update = newest.filter(|newest| *newest > record.current);
                    record.maintenance = maintenance;
                    let is_stale = record
                        .failed_update
                        .as_ref()
                        .is_some_and(|failed| Some(failed.release) != record.update);
                    if is_stale {
                        record.failed_update = None;
                    }
                    record.update
                })
                .await;
            if let Ok(Some(_)) = newer {
                found.push(id);
            }
        }
        if answered {
            let now = self.now();
            let _ = self.change(|state| state.checked_at = Some(now)).await;
        }
        self.changed();
        found
    }

    /// Checks, then installs what it found unless auto-update is off.
    pub(crate) async fn update_all(&self) {
        let found = self.check_updates().await;
        if !self.read(|state| state.auto_update) {
            return;
        }
        for id in found {
            self.update_on_its_own(&id).await;
        }
    }

    /// Installs the newer release of `id` the last check found, as auto-update does. A release
    /// that would not run before is left for the person to ask for; one that failed on the way
    /// is tried again. While a session the plugin hosts goes on, which updating would end, the
    /// update waits for it to end.
    async fn update_on_its_own(&self, id: &str) {
        let failed_before = self.read(|state| {
            state.record(id).is_some_and(|record| {
                record.failed_update.as_ref().is_some_and(|failed| {
                    failed.waits_to_be_asked() && Some(failed.release) == record.update
                })
            })
        });
        if failed_before {
            return;
        }
        if self.waits_for_session(id) {
            return;
        }
        if let Err(error) = self.update_to_newest(id, true).await {
            tracing::info!(plugin = %id, %error, "an automatic update did not happen");
        }
    }

    /// Whether the update of `id` waits for the session it hosts to end, and is held until then.
    fn waits_for_session(&self, id: &str) -> bool {
        if self.runner.hosts_session(id) {
            let is_new = guard(&self.held).insert(id.to_owned());
            // Looked at again once it is held: a session that ended in between told nobody of it.
            if self.runner.hosts_session(id) {
                if is_new {
                    self.note(
                        id,
                        PluginLogLevel::Info,
                        "the update waits for the session it hosts to end",
                    );
                }
                return true;
            }
        }
        guard(&self.held).remove(id);
        false
    }

    /// Installs the updates that waited for a session to end once it has, while auto-update
    /// stays on, until the daemon stops (`stopping`).
    pub(crate) async fn follow_sessions(self: Arc<Self>, stopping: CancellationToken) {
        let mut changes = self.runner.session_changes();
        while changes.changed().await.is_ok() {
            let held: Vec<String> = guard(&self.held).iter().cloned().collect();
            for id in held {
                // Stopping and signing out end every session too: what waits goes on with the
                // next start or sign-in.
                if stopping.is_cancelled() || !self.may_run() {
                    break;
                }
                if self.runner.hosts_session(&id) {
                    continue;
                }
                let is_due = self.read(|state| {
                    state.auto_update
                        && state
                            .record(&id)
                            .is_some_and(|record| record.update.is_some())
                });
                if is_due {
                    self.update_on_its_own(&id).await;
                } else {
                    guard(&self.held).remove(&id);
                }
            }
        }
    }

    /// Installs the store's newest release of `id` and switches to it; answers once it runs.
    /// Nothing newer is fine. An update of it already under way, such as the one a check
    /// starts, is waited for first.
    pub(crate) async fn update(&self, id: &str) -> Result<(), ApiError> {
        self.update_to_newest(id, false).await
    }

    /// [`Self::update`]; `on_its_own`, as auto-update, it leaves a plugin that hosts a session
    /// as it is until the session has ended.
    async fn update_to_newest(&self, id: &str, on_its_own: bool) -> Result<(), ApiError> {
        let slug = self
            .read(|state| state.record(id).map(|record| record.slug.clone()))
            .ok_or_else(|| not_installed(id))?;
        let work = self.begin_after(&slug).await?;
        let _lock = self.lock(&slug).await;
        let record = self
            .read(|state| state.record(id).cloned())
            .ok_or_else(|| not_installed(id))?;
        if let Some(reason) = &record.purged {
            return Err(blocked(reason));
        }
        if record.dev.is_some() {
            return Err(ApiError::invalid_request(
                "a plugin loaded from a folder is built again from it, not updated",
            )
            .with_param("field", "plugin"));
        }
        // The app's windows show it as under way from here on.
        self.changed();
        let loaded = match self.fetch_newer(&record, &work).await {
            Ok(Some(loaded)) => loaded,
            Ok(None) => return Ok(()),
            Err(Stopped { error, release }) => {
                self.update_failed(&record, release, &error).await;
                return Err(error);
            }
        };
        // A session may have begun while it downloaded.
        if on_its_own && self.waits_for_session(id) {
            self.throw_away(id, loaded.release, true).await;
            return Ok(());
        }
        self.switch(record, loaded, &work).await
    }

    /// Gets the store's newest release of `record` ready beside the one that runs; `None` when
    /// it is not newer.
    async fn fetch_newer(
        &self,
        record: &Record,
        work: &Work<'_>,
    ) -> Result<Option<Arc<Loaded>>, Stopped> {
        let (id, slug) = (record.id.as_str(), record.slug.as_str());
        let package = tokio::select! {
            biased;
            () = work.cancel.cancelled() => return Err(Stopped::early(cancelled())),
            package = self.store.package(slug, None) => package.map_err(Stopped::early)?,
        };
        let installed = Installed {
            id,
            kind: record.kind,
            release: record.current,
        };
        let release = match checks::check(&package.document, slug, Some(installed), self.here) {
            Err(error) if error.param("reason") == Some("not_newer") => return Ok(None),
            Err(error) => {
                return Err(Stopped {
                    error,
                    release: Release::new(&package.document.version, package.document.build),
                });
            }
            Ok(release) => release,
        };
        if let Some(block) = self.store.blocked(id, &package.document.version) {
            return Err(Stopped::at(release, blocked(&block.reason)));
        }
        match self
            .prepare(Source::Store(&package), release, &work.cancel)
            .await
        {
            Ok(loaded) => Ok(Some(loaded)),
            Err(error) => {
                self.throw_away(id, release, true).await;
                Err(Stopped::at(release, error))
            }
        }
    }

    /// Keeps why the update of `record` to `release`, or else to the release the last check
    /// found, failed, and says so in its log. One stopped on purpose is no failure.
    async fn update_failed(&self, record: &Record, release: Option<Release>, error: &ApiError) {
        let Some(failure) = failure_of(error) else {
            return;
        };
        let Some(release) = release
            .or(record.update)
            .filter(|release| *release > record.current)
        else {
            return;
        };
        let reason = match error.param("reason") {
            Some(detail) => format!("{} ({detail})", error.message),
            None => error.message.clone(),
        };
        let failed = FailedUpdate {
            release,
            failure,
            reason: reason.clone(),
            at: self.now(),
        };
        let id = record.id.as_str();
        let _ = self
            .change(|state| {
                if let Some(record) = state.record_mut(id) {
                    record.update = Some(release);
                    record.failed_update = Some(failed);
                }
            })
            .await;
        self.note(
            id,
            PluginLogLevel::Warn,
            format!("could not update to {release}: {reason}"),
        );
        self.changed();
    }

    /// Switches `record` to `loaded`, a release in place beside its current one. A store
    /// plugin keeps the release before for its first minute; one loaded from a folder lets it go
    /// at once.
    pub(super) async fn switch(
        &self,
        record: Record,
        loaded: Arc<Loaded>,
        work: &Work<'_>,
    ) -> Result<(), ApiError> {
        let (id, new, old) = (record.id.as_str(), loaded.release, record.current);
        // The blocklist may have named the new release while it downloaded.
        if let Some(block) = self.block_of(&record, &loaded.document.version) {
            self.throw_away(id, new, true).await;
            let error = blocked(&block.reason);
            self.update_failed(&record, Some(new), &error).await;
            return Err(error);
        }
        // Noted first: a switch the computer did not see through is given up at the next start.
        let noted = self
            .change(|state| {
                if let Some(record) = state.record_mut(id) {
                    record.pending = Some(new);
                }
            })
            .await;
        if let Err(error) = noted {
            self.throw_away(id, new, true).await;
            return Err(error);
        }
        let runs = record.enabled;
        if runs {
            self.progress
                .phase(
                    &self.events,
                    &record.slug,
                    PluginPhase::Starting,
                    loaded.document.package.size,
                )
                .await;
            let started = if work.cancel.is_cancelled() {
                Err(None)
            } else {
                self.run(&record, &loaded).await.map_err(Some)
            };
            if let Err(reason) = started {
                let why = reason.clone().unwrap_or_else(|| "cancelled".to_owned());
                self.give_up(&record, new, &why, reason.is_some()).await;
                return Err(match reason {
                    None => cancelled(),
                    Some(reason) => start_failed(&reason),
                });
            }
        }
        let now = self.now();
        let (name, names) = (loaded.manifest.name.clone(), loaded.manifest.names.clone());
        let from_store = record.dev.is_none();
        let dropped = self
            .change(|state| {
                let record = state.record_mut(id)?;
                let dropped = if from_store {
                    record.previous.replace(old)
                } else {
                    Some(old)
                };
                record.current = new;
                record.pending = None;
                record.trial = runs && from_store;
                record.update = None;
                record.failed_update = None;
                record.name = name;
                record.names = names;
                record.updated_at = now;
                dropped
            })
            .await?;
        if let Some(dropped) = dropped.filter(|dropped| *dropped != new) {
            self.throw_away(id, dropped, true).await;
        }
        self.set_loaded(id, Some(Arc::clone(&loaded)));
        self.set_trouble(id, None);
        if from_store {
            self.store
                .report_installed(&record.slug, &loaded.document.version);
        }
        let what = if from_store { "updated" } else { "built again" };
        self.note(
            id,
            PluginLogLevel::Info,
            format!("{what} from {old} to {new}"),
        );
        self.changed();
        if runs && from_store {
            self.on_trial(id, new);
        }
        Ok(())
    }

    /// The new release did not start: the old one runs again and the new one goes.
    async fn give_up(&self, record: &Record, new: Release, reason: &str, note_failure: bool) {
        let id = record.id.as_str();
        self.runner.stop(id, PluginGrantEnd::PluginUpdated).await;
        if let Some(old) = self.loaded(id)
            && let Err(again) = self.run(record, &old).await
        {
            self.set_trouble(id, Some(again));
        }
        self.throw_away(id, new, true).await;
        let at = self.now();
        let failed = (note_failure && record.dev.is_none()).then(|| FailedUpdate {
            release: new,
            failure: PluginUpdateFailure::Start,
            reason: reason.to_owned(),
            at,
        });
        let _ = self
            .change(|state| {
                if let Some(record) = state.record_mut(id) {
                    record.pending = None;
                    if let Some(failed) = failed {
                        record.update = Some(new);
                        record.failed_update = Some(failed);
                    }
                }
            })
            .await;
        if note_failure {
            let old = record.current;
            self.note(
                id,
                PluginLogLevel::Error,
                format!("{new} did not start, so {old} runs again: {reason}"),
            );
        }
        self.changed();
    }

    /// Watches `release` of `id` through its first minute, while the installer lasts.
    pub(super) fn on_trial(&self, id: &str, release: Release) {
        let installer = self.weak();
        let (id, deadline) = (id.to_owned(), Instant::now() + self.timing.trial);
        tokio::spawn(async move {
            loop {
                let Some(watching) = installer.upgrade() else {
                    return;
                };
                // Stopped by a sign-out, it is watched again once it starts with the next.
                if !watching.may_run() {
                    return;
                }
                if let Some(reason) = watching.failing(&id) {
                    watching.roll_back(&id, release, &reason).await;
                    return;
                }
                let now = Instant::now();
                if now >= deadline {
                    watching.passed_trial(&id, release).await;
                    return;
                }
                drop(watching);
                tokio::time::sleep(TRIAL_LOOK.min(deadline - now)).await;
            }
        });
    }

    async fn passed_trial(&self, id: &str, release: Release) {
        let _ = self
            .change(|state| {
                if let Some(record) = state
                    .record_mut(id)
                    .filter(|record| record.current == release)
                {
                    record.trial = false;
                }
            })
            .await;
    }

    /// Why the release on trial counts as not starting: it failed for good, or ended by itself
    /// too many times in a row.
    fn failing(&self, id: &str) -> Option<String> {
        let status = self.runner.status(id)?;
        match status.state {
            RunState::Failed(reason) => Some(reason),
            _ if status.failures >= self.timing.trial_failures => {
                Some(format!("it stopped {} times in a row", status.failures))
            }
            _ => None,
        }
    }

    /// Goes back to the release before `release`, which kept failing in its first minute.
    async fn roll_back(&self, id: &str, release: Release, reason: &str) {
        let Some(slug) = self.read(|state| state.record(id).map(|record| record.slug.clone()))
        else {
            return;
        };
        let _lock = self.lock(&slug).await;
        let Some(mut record) = self.read(|state| state.record(id).cloned()) else {
            return;
        };
        let Some(old) = record
            .previous
            .filter(|_| record.trial && record.current == release)
        else {
            return;
        };
        self.runner.stop(id, PluginGrantEnd::PluginUpdated).await;
        record.current = old;
        match self.load(&record, old).await {
            Ok(loaded) => {
                if let Err(again) = self.run(&record, &loaded).await {
                    self.set_trouble(id, Some(again));
                }
                self.set_loaded(id, Some(loaded));
            }
            Err(trouble) => {
                self.set_loaded(id, None);
                self.set_trouble(id, Some(trouble));
            }
        }
        let at = self.now();
        let saved = self
            .change(|state| {
                if let Some(record) = state.record_mut(id) {
                    record.current = old;
                    record.previous = None;
                    record.trial = false;
                    record.updated_at = at;
                    record.update = Some(release);
                    record.failed_update = Some(FailedUpdate {
                        release,
                        failure: PluginUpdateFailure::Crashed,
                        reason: reason.to_owned(),
                        at,
                    });
                }
            })
            .await;
        if saved.is_ok() {
            let folder = self.layout.release(id, release);
            let _ = blocking(move || {
                remove_tree(&folder)
                    .map_err(|error| io_failed("could not remove a release", &error))
            })
            .await;
        }
        self.note(
            id,
            PluginLogLevel::Error,
            format!("{release} kept failing after the update, so {old} runs again: {reason}"),
        );
        self.changed();
    }

    /// Checks for updates at the start and every six hours, until the daemon stops.
    pub(crate) async fn follow_updates(self: Arc<Self>) {
        loop {
            self.update_all().await;
            tokio::time::sleep(self.timing.update_every).await;
        }
    }

    pub(crate) async fn set_auto_update(&self, enabled: bool) -> Result<(), ApiError> {
        self.change(|state| state.auto_update = enabled).await?;
        self.changed();
        if enabled && let Some(installer) = self.me() {
            tokio::spawn(async move { installer.update_all().await });
        }
        Ok(())
    }
}

/// An update that stopped before switching over, and the release it was about once known.
struct Stopped {
    error: ApiError,
    release: Option<Release>,
}

impl Stopped {
    fn early(error: ApiError) -> Self {
        Self {
            error,
            release: None,
        }
    }

    fn at(release: Release, error: ApiError) -> Self {
        Self {
            error,
            release: Some(release),
        }
    }
}

/// What the app tells the person of an update that failed before it could start; `None` for
/// one stopped on purpose or already under way, and while nobody is signed in, when the store
/// gives nothing.
fn failure_of(error: &ApiError) -> Option<PluginUpdateFailure> {
    Some(match error.code {
        ErrorCode::Cancelled | ErrorCode::Busy | ErrorCode::AuthRequired => return None,
        ErrorCode::PluginPackageInvalid => PluginUpdateFailure::Package,
        ErrorCode::PluginNeedsNewerApp => PluginUpdateFailure::NeedsNewerApp,
        // Not compiled, or no program for this computer.
        ErrorCode::PluginStartFailed | ErrorCode::PluginUnsupported => PluginUpdateFailure::Prepare,
        ErrorCode::PluginBlocked => PluginUpdateFailure::Blocked,
        ErrorCode::Internal => PluginUpdateFailure::Other,
        _ => PluginUpdateFailure::Download,
    })
}

#[cfg(test)]
#[path = "updating_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod waiting_tests;
