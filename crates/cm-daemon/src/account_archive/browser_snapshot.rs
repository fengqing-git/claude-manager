#[path = "browser_paths.rs"]
pub(super) mod paths;

#[cfg(target_os = "macos")]
#[path = "browser_snapshot_native.rs"]
mod native;
#[cfg(target_os = "macos")]
pub(super) use native::{Snapshot, copy, fresh, make_directory};

#[cfg(windows)]
#[path = "browser_snapshot_windows.rs"]
mod windows;
#[cfg(windows)]
pub(super) use windows::{Snapshot, copy, fresh, make_directory};

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) struct Snapshot;

#[cfg(not(any(target_os = "macos", windows)))]
impl Snapshot {
    pub fn scan(
        &self,
        _: &tokio_util::sync::CancellationToken,
    ) -> super::error::Result<Vec<super::format::Entry>> {
        Err(super::error::ArchiveError::Platform)
    }

    pub fn verify_source(
        &self,
        _: &tokio_util::sync::CancellationToken,
    ) -> super::error::Result<()> {
        Err(super::error::ArchiveError::Platform)
    }

    pub fn open(&self, _: &str) -> super::error::Result<std::fs::File> {
        Err(super::error::ArchiveError::Platform)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn make_directory(_: &std::path::Path, _: &str) -> super::error::Result<()> {
    Err(super::error::ArchiveError::Platform)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn fresh(_: &std::path::Path, _: &str, _: bool) -> super::error::Result<std::fs::File> {
    Err(super::error::ArchiveError::Platform)
}

#[cfg(all(test, target_os = "macos"))]
#[path = "browser_snapshot_tests.rs"]
mod tests;
