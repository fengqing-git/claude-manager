//! Updates of the app: reading the signed pointer to the newest release on the release site
//! (when the daemon starts, every six hours, and on demand), downloading it into
//! `<data>/updates`, and verifying it with the release keys built into the app. The app shell
//! installs it.
//!
//! The account server's `/v1/updates` is asked at the same time, for the minimum version and
//! the features it turned off only; its own idea of the newest release is not used, and an
//! unreachable server stops nothing. Its `update_required` (from `/v1/updates` or any other
//! request) makes the status `required`; accounts then can't start until the app is updated.

mod download;
mod release;
pub(crate) mod version;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_model::{Language, Preferences};
use cm_proto::{ApiError, ErrorCode, Event, UpdateFile, UpdateRelease, UpdateState, UpdateStatus};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use self::download::{Download, DownloadError, file_sha256};
use self::release::VerifiedRelease;
use self::version::Version;
use crate::auth::Auth;
use crate::auth::signed::Signed;
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::releases::{FetchError, ReleaseConfig};

/// How long one check may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Larger than any pointer, notes in three languages included.
const MAX_POINTER: usize = 256 * 1024;
/// Download progress reaches clients at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
const RECORD: &str = "verified.json";

pub(crate) struct Updates {
    auth: Arc<Auth>,
    releases: ReleaseConfig,
    /// The interface language picks the release notes.
    preferences: watch::Receiver<Preferences>,
    /// `<data>/updates`: at most one release, in `<version>/`.
    folder: PathBuf,
    events: EventBus,
    state: Mutex<State>,
    downloading: Mutex<Option<CancellationToken>>,
    interval: Duration,
    /// Each answer's `disabledFeatures`, for the chat engine's switch.
    features: tokio::sync::watch::Sender<crate::chat::engine_switch::FeatureWord>,
}

#[derive(Default)]
struct State {
    latest: Option<VerifiedRelease>,
    minimum: Option<String>,
    phase: Phase,
    checked_at: Option<Timestamp>,
    last_progress: Option<Instant>,
    published: Option<UpdateStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading {
        received: u64,
    },
    Ready,
    Failed(ApiError),
}

/// What `verified.json` keeps next to a finished download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    version: String,
    platform: String,
    file: String,
    size: u64,
    sha256: String,
}

impl Updates {
    pub(crate) fn new(
        auth: Arc<Auth>,
        releases: ReleaseConfig,
        preferences: watch::Receiver<Preferences>,
        data_dir: &Path,
        events: EventBus,
    ) -> Arc<Self> {
        let interval = auth
            .server()
            .map_or(Duration::from_secs(6 * 60 * 60), |server| {
                server.intervals().updates
            });
        if !releases.has_app_updates() {
            tracing::info!("this build names no release repository; it never updates itself");
        }
        Arc::new(Self {
            auth,
            releases,
            preferences,
            folder: data_dir.join("updates"),
            events,
            state: Mutex::new(State::default()),
            downloading: Mutex::new(None),
            interval,
            features: tokio::sync::watch::channel(Default::default()).0,
        })
    }

    /// The `disabledFeatures` of every answer from now on; failed checks send nothing.
    pub(crate) fn features(
        &self,
    ) -> tokio::sync::watch::Receiver<crate::chat::engine_switch::FeatureWord> {
        self.features.subscribe()
    }

    pub(crate) fn status(&self) -> UpdateStatus {
        let state = self.lock();
        self.describe(&state)
    }

    /// Looks for a newer release now. With `manual`, a failure shows (as "couldn't check"
    /// while no release is known); a background one is only logged.
    pub(crate) async fn check(&self, manual: bool) -> UpdateStatus {
        let platform = crate::auth::device::manifest_platform();
        let previous = {
            let mut state = self.lock();
            let previous = state.phase.clone();
            if !matches!(state.phase, Phase::Downloading { .. }) {
                state.phase = Phase::Checking;
            }
            previous
        };
        self.publish();
        let server = async {
            tokio::time::timeout(
                CHECK_TIMEOUT,
                self.auth.updates(platform, cm_proto::VERSION),
            )
            .await
            .unwrap_or_else(|_| Some(Err(crate::auth::errors_unreachable())))
        };
        let newest = async {
            tokio::time::timeout(CHECK_TIMEOUT, self.newest(platform))
                .await
                .unwrap_or_else(|_| {
                    Some(Err(could_not_check(&FetchError::Unreachable(
                        "it did not answer in time".into(),
                    ))))
                })
        };
        let (server, newest) = tokio::join!(server, newest);
        match server {
            None => {}
            Some(Ok(answer)) => self.heard_from_server(answer),
            Some(Err(error)) => {
                tracing::info!(code = %error.code, "could not ask the account server about updates");
            }
        }
        match newest {
            None => self.settle(previous, None),
            Some(Ok(latest)) => self.found(latest, platform).await,
            Some(Err(error)) => {
                tracing::info!(code = %error.code, reason = error.param("reason"), "could not check for updates");
                self.settle(previous, manual.then_some(error));
            }
        }
        self.publish();
        self.status()
    }

    /// The newest release when it is newer than this version; `None` when this build never
    /// updates itself.
    async fn newest(&self, platform: &str) -> Option<Result<Option<VerifiedRelease>, ApiError>> {
        let url = self.releases.latest_url(platform)?;
        let fetched = async {
            let body = self
                .releases
                .client()?
                .fetch_small(url, MAX_POINTER)
                .await?;
            serde_json::from_slice::<Signed>(&body)
                .map_err(|_| FetchError::Refused("the pointer is not a signed document".into()))
        };
        let pointer = match fetched.await {
            Ok(pointer) => pointer,
            Err(error) => return Some(Err(could_not_check(&error))),
        };
        Some(match release::verify(&pointer, &self.releases, platform) {
            Ok(release) => Ok((release.version > Version::current()).then_some(release)),
            Err(error) => {
                tracing::error!(%error, "refused the release site's newest release");
                Err(invalid(&error.to_string())
                    .with_param("stage", "check")
                    .with_param("reason", "invalid"))
            }
        })
    }

    /// Starts downloading the newest release; progress follows as `update.changed`.
    pub(crate) fn download(self: &Arc<Self>) -> Result<UpdateStatus, ApiError> {
        let (release, platform) = {
            let mut state = self.lock();
            let Some(release) = state.latest.clone() else {
                return Err(ApiError::new(
                    ErrorCode::NotFound,
                    "there is no newer release",
                ));
            };
            match state.phase {
                Phase::Ready | Phase::Downloading { .. } => {
                    drop(state);
                    return Ok(self.status());
                }
                _ => {}
            }
            state.phase = Phase::Downloading { received: 0 };
            (release, crate::auth::device::manifest_platform())
        };
        let cancel = CancellationToken::new();
        *lock(&self.downloading) = Some(cancel.clone());
        self.publish();
        let updates = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = tokio::select! {
                outcome = updates.fetch(&release, platform) => outcome,
                () = cancel.cancelled() => return,
            };
            *lock(&updates.downloading) = None;
            {
                let mut state = updates.lock();
                if state.latest.as_ref() != Some(&release) {
                    return;
                }
                state.phase = match outcome {
                    Ok(()) => {
                        tracing::info!(version = %release.version, "downloaded and verified an update");
                        Phase::Ready
                    }
                    Err(error) => {
                        tracing::warn!(code = %error.code, version = %release.version, "could not download an update");
                        Phase::Failed(error)
                    }
                };
            }
            updates.publish();
        });
        Ok(self.status())
    }

    /// The verified download, checked once more, for the app shell to install.
    pub(crate) async fn file(&self) -> Result<UpdateFile, ApiError> {
        let release = {
            let state = self.lock();
            match (&state.phase, &state.latest) {
                (Phase::Ready, Some(release)) => release.clone(),
                _ => return Err(ApiError::new(ErrorCode::NotFound, "no update is ready")),
            }
        };
        let path = self.target(&release);
        let checked = path.clone();
        let digest = tokio::task::spawn_blocking(move || file_sha256(&checked))
            .await
            .map_err(crate::errors::api)?;
        match digest {
            Ok((sha256, size)) if sha256 == release.sha256 && size == release.size => {
                Ok(UpdateFile {
                    version: release.version.to_string(),
                    platform: crate::auth::device::manifest_platform().to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    sha256: release.sha256_hex(),
                })
            }
            _ => {
                {
                    let mut state = self.lock();
                    state.phase = Phase::Failed(invalid("the downloaded update changed"));
                }
                self.publish();
                self.forget_downloads(None).await;
                Err(invalid("the downloaded update changed"))
            }
        }
    }

    /// The account server's minimum version and the features it turned off.
    fn heard_from_server(&self, answer: crate::auth::wire::UpdatesAnswer) {
        self.features.send_modify(|word| {
            word.serial += 1;
            word.disabled.clone_from(&answer.disabled_features);
        });
        self.auth
            .set_minimum(answer.minimum_version.clone().filter(|_| answer.required));
        self.lock().minimum = answer.minimum_version;
    }

    /// The release site answered: `latest` is newer than this version, or there is nothing.
    async fn found(&self, latest: Option<VerifiedRelease>, platform: &str) {
        let ready = match &latest {
            Some(release) => self.is_downloaded(release, platform).await,
            None => false,
        };
        if latest.is_none() {
            self.forget_downloads(None).await;
        }
        let mut state = self.lock();
        let is_same = state.latest == latest;
        state.checked_at = Some(Timestamp::now());
        state.phase = match &latest {
            Some(_) if ready => Phase::Ready,
            Some(_) if is_same && matches!(state.phase, Phase::Downloading { .. }) => {
                state.phase.clone()
            }
            _ => Phase::Idle,
        };
        if !is_same {
            if let Some(cancel) = lock(&self.downloading).take() {
                cancel.cancel();
            }
            if matches!(state.phase, Phase::Downloading { .. }) {
                state.phase = Phase::Idle;
            }
        }
        state.latest = latest;
    }

    /// After a check that found nothing new; a failure shows only while no release is known,
    /// since the one known still holds.
    fn settle(&self, previous: Phase, failure: Option<ApiError>) {
        let mut state = self.lock();
        if matches!(state.phase, Phase::Checking) {
            state.phase = match failure {
                Some(error) if state.latest.is_none() => Phase::Failed(error),
                _ if matches!(previous, Phase::Checking) => Phase::Idle,
                _ => previous,
            };
        }
    }

    async fn fetch(&self, release: &VerifiedRelease, platform: &str) -> Result<(), ApiError> {
        self.forget_downloads(Some(&release.version)).await;
        let folder = self.folder.join(release.version.to_string());
        let creating = folder.clone();
        tokio::task::spawn_blocking(move || cm_platform::create_private_dir(&creating))
            .await
            .map_err(crate::errors::api)?
            .map_err(|error| failed(&crate::errors::Chain(&error).to_string()))?;
        let client = self
            .releases
            .client()
            .map_err(|error| failed(&error.to_string()))?;
        let download = Download {
            client: client.http(),
            url: release.url.clone(),
            target: self.target(release),
            size: release.size,
            sha256: release.sha256,
        };
        let progress = |received: u64| self.progressed(received);
        match download.run(&progress).await {
            Ok(()) => {}
            Err(DownloadError::Mismatch(what)) => {
                return Err(invalid(&format!("the download's {what} differs")));
            }
            Err(error) => return Err(failed(&error.to_string())),
        }
        let record = Record {
            version: release.version.to_string(),
            platform: platform.to_owned(),
            file: release.file.clone(),
            size: release.size,
            sha256: release.sha256_hex(),
        };
        let bytes = serde_json::to_vec(&record).map_err(crate::errors::api)?;
        crate::auth::write_private(&folder.join(RECORD), &bytes)
            .map_err(|error| failed(&error.to_string()))
    }

    fn progressed(&self, received: u64) {
        let is_due = {
            let mut state = self.lock();
            if !matches!(state.phase, Phase::Downloading { .. }) {
                return;
            }
            state.phase = Phase::Downloading { received };
            let is_due = state
                .last_progress
                .is_none_or(|last| last.elapsed() >= PROGRESS_EVERY);
            if is_due {
                state.last_progress = Some(Instant::now());
            }
            is_due
        };
        if is_due {
            self.publish();
        }
    }

    /// Whether this release is already downloaded and was verified.
    async fn is_downloaded(&self, release: &VerifiedRelease, platform: &str) -> bool {
        let folder = self.folder.join(release.version.to_string());
        let target = self.target(release);
        let expected = Record {
            version: release.version.to_string(),
            platform: platform.to_owned(),
            file: release.file.clone(),
            size: release.size,
            sha256: release.sha256_hex(),
        };
        tokio::task::spawn_blocking(move || {
            let Ok(Some(bytes)) = crate::auth::read_private(&folder.join(RECORD), 4096) else {
                return false;
            };
            serde_json::from_slice::<Record>(&bytes).is_ok_and(|record| record == expected)
                && std::fs::symlink_metadata(&target)
                    .is_ok_and(|metadata| metadata.is_file() && metadata.len() == expected.size)
        })
        .await
        .unwrap_or(false)
    }

    /// Removes downloads of every version but `keep`.
    async fn forget_downloads(&self, keep: Option<&Version>) {
        let folder = self.folder.clone();
        let keep = keep.map(ToString::to_string);
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                return;
            };
            for entry in entries.flatten() {
                if keep.as_deref() == entry.file_name().to_str() {
                    continue;
                }
                let path = entry.path();
                let removed = match entry.file_type() {
                    Ok(kind) if kind.is_dir() => std::fs::remove_dir_all(&path),
                    _ => std::fs::remove_file(&path),
                };
                if let Err(error) = removed {
                    tracing::warn!(path = %path.display(), %error, "could not remove an old update");
                }
            }
        })
        .await;
    }

    fn target(&self, release: &VerifiedRelease) -> PathBuf {
        self.folder
            .join(release.version.to_string())
            .join(&release.file)
    }

    fn describe(&self, state: &State) -> UpdateStatus {
        let required = self.auth.required_minimum();
        UpdateStatus {
            current: cm_proto::VERSION.to_owned(),
            latest: state.latest.as_ref().map(|release| UpdateRelease {
                version: release.version.to_string(),
                notes: release.notes.pick(self.language()),
                published_at: Some(release.published_at),
                size: release.size,
            }),
            required: required.is_some(),
            minimum_version: required.or_else(|| state.minimum.clone()),
            state: match &state.phase {
                Phase::Idle if state.latest.is_some() => UpdateState::Available,
                Phase::Idle => UpdateState::Idle,
                Phase::Checking => UpdateState::Checking,
                Phase::Downloading { received } => UpdateState::Downloading {
                    received: *received,
                    total: state.latest.as_ref().map_or(0, |release| release.size),
                },
                Phase::Ready => UpdateState::Ready,
                Phase::Failed(error) => UpdateState::Failed {
                    error: error.clone(),
                },
            },
            checked_at: state.checked_at,
        }
    }

    /// Tells clients about the status if it changed.
    fn publish(&self) {
        let status = {
            let mut state = self.lock();
            let status = self.describe(&state);
            if state.published.as_ref() == Some(&status) {
                return;
            }
            state.published = Some(status.clone());
            status
        };
        self.events.publish(Event::UpdateChanged(Box::new(status)));
    }

    fn language(&self) -> Language {
        let preference = self.preferences.borrow().language;
        preference.resolve(cm_platform::system_locale().as_deref())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}

/// Checks when the daemon starts and every six hours, and passes on the required state.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move {
        let updates = Arc::clone(&daemon.updates);
        let mut minimum = daemon.auth.watch_minimum();
        let mut preferences = updates.preferences.clone();
        let mut next = tokio::time::Instant::now();
        loop {
            tokio::select! {
                () = daemon.shutdown.cancelled() => return,
                () = tokio::time::sleep_until(next) => {
                    updates.check(false).await;
                    next = tokio::time::Instant::now() + updates.interval;
                }
                changed = minimum.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    updates.publish();
                }
                // The notes follow the interface language.
                changed = preferences.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    updates.publish();
                }
            }
        }
    });
}

fn invalid(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::UpdateInvalid,
        format!("the update was refused: {detail}"),
    )
}

/// The release site could not say what is newest.
fn could_not_check(error: &FetchError) -> ApiError {
    let reason = match error {
        FetchError::NotPublished => "not_published",
        FetchError::RateLimited => "rate_limited",
        FetchError::Unreachable(_) => "unreachable",
        FetchError::Refused(_) => "refused",
    };
    failed(&error.to_string())
        .with_param("stage", "check")
        .with_param("reason", reason)
}

fn failed(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::UpdateFailed,
        format!("the update failed: {detail}"),
    )
    .with_param("detail", detail)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values; consistent after any panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::download::part_path;
    use super::release::hex;
    use super::*;

    #[test]
    fn partial_downloads_sit_next_to_the_target() {
        assert_eq!(
            part_path(Path::new("/x/0.2.0/app.zip")),
            Path::new("/x/0.2.0/app.zip.part")
        );
    }

    #[test]
    fn errors_say_what_failed() {
        assert_eq!(invalid("x").code, ErrorCode::UpdateInvalid);
        let error = failed("disk full");
        assert_eq!(error.code, ErrorCode::UpdateFailed);
        assert_eq!(error.param("detail"), Some("disk full"));
        assert_eq!(hex(&[0xab, 0x01]), "ab01");
        let error = could_not_check(&FetchError::RateLimited);
        assert_eq!(error.code, ErrorCode::UpdateFailed);
        assert_eq!(error.param("stage"), Some("check"));
        assert_eq!(error.param("reason"), Some("rate_limited"));
        assert_eq!(
            could_not_check(&FetchError::NotPublished).param("reason"),
            Some("not_published")
        );
    }
}
