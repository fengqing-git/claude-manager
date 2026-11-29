//! The Linux base image this build pins, as the signed component list of its release on the
//! release site describes it (`source`), installed through cm-vm's image cache: one install at
//! a time, cancellable (a partial download resumes later), progress as `component.changed`
//! events at most four times a second.

mod files;
mod linux;
mod manifest;
pub(crate) mod source;
pub(crate) mod throttle;

use std::path::PathBuf;
use std::sync::Arc;

use cm_proto::{ApiError, ComponentInfo};
use cm_vm::image::ImageCache;
use tokio_util::sync::CancellationToken;

use self::linux::Linux;
use crate::events::EventBus;
use crate::releases::ReleaseConfig;

pub(crate) struct Components {
    linux: Arc<Linux>,
}

/// Where components live: `components/linux`, `downloads`, and the trash for removals.
pub(crate) struct ComponentPaths {
    pub(crate) linux: PathBuf,
    pub(crate) downloads: PathBuf,
    pub(crate) trash: PathBuf,
}

impl Components {
    /// Reads what is installed. Blocks briefly on the file system.
    pub(crate) fn open(
        paths: ComponentPaths,
        releases: ReleaseConfig,
        events: EventBus,
    ) -> Result<Self, cm_vm::image::ImageError> {
        Ok(Self {
            linux: Arc::new(Linux::open(paths, releases, events)?),
        })
    }

    pub(crate) fn list(&self) -> Vec<ComponentInfo> {
        vec![self.linux.info()]
    }

    /// Starts installing the Linux base image this build pins.
    pub(crate) fn install(&self) -> ComponentInfo {
        Linux::install(&self.linux)
    }

    pub(crate) async fn cancel(&self) -> ComponentInfo {
        self.linux.cancel().await
    }

    /// Refused with `busy` while installing, or while `is_in_use` says an account is copying
    /// the image.
    pub(crate) async fn remove(&self, is_in_use: bool) -> Result<ComponentInfo, ApiError> {
        self.linux.remove(is_in_use).await
    }

    /// The image cache accounts clone their disks from.
    pub(crate) fn images(&self) -> Arc<ImageCache> {
        self.linux.images()
    }

    /// Whether a Linux base image is installed.
    pub(crate) fn has_linux(&self) -> bool {
        self.linux.info().version.is_some()
    }

    /// Installs the Linux base image unless it is there, or joins the install under way,
    /// reporting its download percentage. Giving up (`cancel`) does not stop the install.
    pub(crate) async fn ensure_linux(
        &self,
        progress: &(dyn Fn(Option<u8>) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(), ApiError> {
        Linux::ensure(&self.linux, progress, cancel).await
    }
}
