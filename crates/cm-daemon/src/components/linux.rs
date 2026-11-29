//! The Linux base image: what is installed, and one install at a time.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_proto::{ApiError, ComponentId, ComponentInfo, ComponentState, ErrorCode, Event};
use cm_vm::image::{ImageCache, ImageError, ImageProgress, ImageSource};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::ComponentPaths;
use super::files::{discard, has_complete_download};
use super::throttle::Throttle;
use crate::errors::{Chain, api};
use crate::events::EventBus;
use crate::releases::ReleaseConfig;

const MIB: u64 = 1 << 20;
/// How long `cancel` waits for the install to wind down before answering.
const CANCEL_WAIT: Duration = Duration::from_secs(5);
/// What error messages call the component.
const NAME: &str = "Linux";

pub(super) struct Linux {
    images: Arc<ImageCache>,
    /// Where the pinned image's signed component list is published.
    releases: ReleaseConfig,
    paths: ComponentPaths,
    events: EventBus,
    info: watch::Sender<ComponentInfo>,
    /// The install under way, if any.
    task: Mutex<Option<CancellationToken>>,
    throttle: Mutex<Throttle>,
}

impl Linux {
    /// Blocks briefly on the file system.
    pub(super) fn open(
        paths: ComponentPaths,
        releases: ReleaseConfig,
        events: EventBus,
    ) -> Result<Self, ImageError> {
        // Only installs the version this build pins; Debian's own "latest" is never asked.
        let images = Arc::new(
            ImageCache::new(
                paths.linux.clone(),
                paths.downloads.clone(),
                ImageSource::default(),
            )?
            .with_redirect_origins(releases.origins()),
        );
        let (version, size_mib) = installed(&images);
        let state = if version.is_some() {
            ComponentState::Installed
        } else {
            ComponentState::NotInstalled
        };
        let mut info = ComponentInfo::new(ComponentId::Linux, state);
        info.version = version;
        info.size_mib = size_mib;
        Ok(Self {
            images,
            releases,
            paths,
            events,
            info: watch::Sender::new(info),
            task: Mutex::new(None),
            throttle: Mutex::new(Throttle::default()),
        })
    }

    pub(super) fn info(&self) -> ComponentInfo {
        self.info.borrow().clone()
    }

    pub(super) fn images(&self) -> Arc<ImageCache> {
        Arc::clone(&self.images)
    }

    /// Starts installing the pinned version, unless an install is under way.
    pub(super) fn install(linux: &Arc<Self>) -> ComponentInfo {
        let cancel = {
            let mut task = linux.task();
            if task.is_some() {
                return linux.info();
            }
            let cancel = CancellationToken::new();
            *task = Some(cancel.clone());
            cancel
        };
        linux.update(true, |info| info.state = ComponentState::Resolving);
        tracing::info!("installing the Linux base image");
        tokio::spawn(Self::run_install(Arc::clone(linux), cancel));
        linux.info()
    }

    async fn run_install(linux: Arc<Self>, cancel: CancellationToken) {
        let progress = |step: ImageProgress| linux.progressed(step);
        let install = async {
            let image = super::source::linux_image(&linux.releases)
                .await
                .map_err(Failure::Manifest)?;
            linux
                .images
                .install_pinned(&image, &progress)
                .await
                .map_err(Failure::Image)
        };
        tokio::pin!(install);
        let mut steps = linux.info.subscribe();
        let mut is_cancel_deferred = false;
        let outcome = loop {
            tokio::select! {
                result = &mut install => break Some(result),
                () = cancel.cancelled(), if !is_cancel_deferred => {
                    // Unpacking runs on a thread of its own that dropping the install does not
                    // stop, and a later install would race it on the same files.
                    if !linux.may_be_unpacking().await {
                        break None;
                    }
                    tracing::debug!("the Linux download is complete; unpacking finishes first");
                    is_cancel_deferred = true;
                }
                // Looks again after each step: a stale download that fails its check is
                // fetched anew, and that part can stop.
                changed = steps.changed(), if is_cancel_deferred => match changed {
                    Ok(()) => is_cancel_deferred = false,
                    // `linux` owns the sender, so this does not happen; finish regardless.
                    Err(_) => break Some((&mut install).await),
                },
            }
        };
        let images = Arc::clone(&linux.images);
        let (version, size_mib) = tokio::task::spawn_blocking(move || installed(&images))
            .await
            .unwrap_or_default();
        let state = match outcome {
            Some(Ok(image)) => {
                tracing::info!(version = %image.version, "installed the Linux base image");
                ComponentState::Installed
            }
            Some(Err(Failure::Image(error))) => {
                tracing::warn!(error = %Chain(&error), "installing the Linux base image failed");
                ComponentState::Failed {
                    error: image_error(&error),
                }
            }
            Some(Err(Failure::Manifest(error))) => {
                tracing::warn!(code = %error.code, "no Linux base image to install");
                ComponentState::Failed {
                    error: with_component(error),
                }
            }
            None => {
                tracing::info!("installing the Linux base image was cancelled");
                if version.is_some() {
                    ComponentState::Installed
                } else {
                    ComponentState::NotInstalled
                }
            }
        };
        *linux.task() = None;
        linux.update(true, |info| {
            info.state = state;
            info.version = version;
            info.size_mib = size_mib;
        });
    }

    /// Whether unpacking may have begun: `ImageCache` keeps a download as
    /// `<version>.tar.xz.part` until its checksum matches, then renames it and unpacks it.
    async fn may_be_unpacking(&self) -> bool {
        matches!(self.info().state, ComponentState::Extracting { .. })
            || has_complete_download(&self.paths.downloads).await
    }

    fn progressed(&self, step: ImageProgress) {
        let state = match step {
            ImageProgress::Resolving => ComponentState::Resolving,
            ImageProgress::Downloading { received, total } => ComponentState::Downloading {
                percent: total.and_then(|total| percent(received, total)),
                received_mib: mib(received),
                total_mib: total.map(mib),
            },
            ImageProgress::Extracting { written, total } => ComponentState::Extracting {
                percent: percent(written, total),
            },
            // The install's own end decides the final state.
            ImageProgress::Ready => return,
        };
        self.update(false, |info| info.state = state);
    }

    /// Stops the install under way, unless its download is complete and only unpacking is
    /// left; a partial download stays to resume later.
    pub(super) async fn cancel(&self) -> ComponentInfo {
        let Some(token) = self.task().clone() else {
            return self.info();
        };
        token.cancel();
        let mut info = self.info.subscribe();
        let settled = info.wait_for(|info| !info.state.is_busy());
        let _ = tokio::time::timeout(CANCEL_WAIT, settled).await;
        self.info()
    }

    /// Moves the installed images to the trash. Accounts keep their own disks.
    pub(super) async fn remove(&self, is_in_use: bool) -> Result<ComponentInfo, ApiError> {
        if self.task().is_some() || is_in_use {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "the Linux base image is being installed or copied",
            ));
        }
        let linux = self.paths.linux.clone();
        let downloads = self.paths.downloads.clone();
        let trashed = self
            .paths
            .trash
            .join(format!("linux-{}", Timestamp::now().as_millisecond()));
        tokio::task::spawn_blocking(move || discard(&linux, &downloads, &trashed))
            .await
            .map_err(api)?
            .map_err(|error| {
                crate::errors::internal("could not remove the Linux base image", &error)
            })?;
        tracing::info!("removed the Linux base image");
        self.update(true, |info| {
            info.state = ComponentState::NotInstalled;
            info.version = None;
            info.size_mib = None;
        });
        Ok(self.info())
    }

    /// Waits for an installed image, starting (or joining) an install when there is none.
    pub(super) async fn ensure(
        linux: &Arc<Self>,
        progress: &(dyn Fn(Option<u8>) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(), ApiError> {
        if linux.info().version.is_some() {
            return Ok(());
        }
        let mut info = linux.info.subscribe();
        Self::install(linux);
        let mut reported = None;
        loop {
            let current = info.borrow_and_update().clone();
            match current.state {
                ComponentState::Installed => return Ok(()),
                ComponentState::Failed { error } => return Err(error),
                ComponentState::NotInstalled => {
                    return Err(ApiError::new(
                        ErrorCode::Cancelled,
                        "the Linux download was cancelled",
                    ));
                }
                ComponentState::Downloading { percent, .. } if reported != Some(percent) => {
                    reported = Some(percent);
                    progress(percent);
                }
                ComponentState::Resolving
                | ComponentState::Downloading { .. }
                | ComponentState::Extracting { .. } => {}
            }
            tokio::select! {
                changed = info.changed() => if changed.is_err() {
                    return Err(ApiError::internal("the component manager went away"));
                },
                () = cancel.cancelled() => {
                    return Err(ApiError::new(ErrorCode::Cancelled, "the start was cancelled"));
                }
            }
        }
    }

    /// Changes the info and tells clients, at most four times a second unless `is_final`.
    fn update(&self, is_final: bool, change: impl FnOnce(&mut ComponentInfo)) {
        let mut changed = false;
        self.info.send_if_modified(|info| {
            let before = info.clone();
            change(info);
            changed = *info != before;
            changed
        });
        if !changed && !is_final {
            return;
        }
        let info = self.info();
        let is_allowed = self
            .throttle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .allows(&info.state, Instant::now());
        if is_final || is_allowed {
            self.events.publish(Event::ComponentChanged(info));
        }
    }

    fn task(&self) -> std::sync::MutexGuard<'_, Option<CancellationToken>> {
        // Holding the token is all the lock guards; it is consistent after any panic.
        self.task.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The installed version and the space it takes. Blocking.
fn installed(images: &ImageCache) -> (Option<String>, Option<u32>) {
    match images.current() {
        Ok(Some(image)) => {
            // The disk is sparse: count the blocks it really uses.
            let size = std::fs::metadata(&image.disk)
                .map(|metadata| {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        metadata.blocks() * 512
                    }
                    #[cfg(windows)]
                    {
                        metadata.len()
                    }
                })
                .ok();
            (Some(image.version), size.map(mib))
        }
        Ok(None) => (None, None),
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "the installed Linux base image is unreadable");
            (None, None)
        }
    }
}

enum Failure {
    /// No usable image is published for this version (or the release site couldn't be asked).
    Manifest(ApiError),
    Image(ImageError),
}

fn with_component(error: ApiError) -> ApiError {
    if error.code == ErrorCode::DownloadFailed {
        error.with_param("component", NAME)
    } else {
        error
    }
}

/// What a failed install means for the user.
fn image_error(error: &ImageError) -> ApiError {
    let code = match error {
        ImageError::ChecksumMismatch { .. } => ErrorCode::ChecksumMismatch,
        ImageError::Io { source, .. } if source.kind() == std::io::ErrorKind::StorageFull => {
            ErrorCode::NotEnoughDisk
        }
        _ => ErrorCode::DownloadFailed,
    };
    ApiError::new(code, Chain(error).to_string())
        .with_param("component", NAME)
        .with_param("detail", Chain(error).to_string())
}

fn percent(done: u64, total: u64) -> Option<u8> {
    (total > 0).then(|| u8::try_from((done.min(total) * 100) / total).unwrap_or(100))
}

fn mib(bytes: u64) -> u32 {
    u32::try_from(bytes / MIB).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_whole_percent_and_mebibytes() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(1, 3), Some(33));
        assert_eq!(percent(5, 3), Some(100));
        assert_eq!(mib(3 * MIB + 1), 3);
    }

    #[test]
    fn failures_name_the_component() {
        let error = image_error(&ImageError::ChecksumMismatch {
            file: "image.tar.xz".into(),
        });
        assert_eq!(error.code, ErrorCode::ChecksumMismatch);
        assert_eq!(error.param("component"), Some(NAME));
        let error = image_error(&ImageError::Download("reset".into()));
        assert_eq!(error.code, ErrorCode::DownloadFailed);
    }
}
