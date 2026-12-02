//! The downloads in `<data>/updates/<version>/`: the file of a release that is wanted (a patch
//! first when there is one, then the whole release), `verified.json` once it verified, and
//! nothing of other versions.

use std::path::PathBuf;

use cm_proto::ApiError;
use serde::{Deserialize, Serialize};

use super::choice::Wanted;
use super::download::{self, Download, DownloadError};
use super::release::{ReleaseFile, VerifiedRelease};
use super::version::Version;
use super::{Phase, RECORD, Updates, failed, invalid};
use crate::releases::ReleaseClient;

/// What `verified.json` keeps next to a finished download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    version: String,
    platform: String,
    file: String,
    size: u64,
    sha256: String,
}

pub(super) fn record(release: &VerifiedRelease, file: &ReleaseFile, platform: &str) -> Record {
    Record {
        version: release.version.to_string(),
        platform: platform.to_owned(),
        file: file.file.clone(),
        size: file.size,
        sha256: file.sha256_hex(),
    }
}

/// Why a file did not download: the file itself (its bytes are not the signed ones, or the
/// release site doesn't have it), or the way there (the network, the disk).
struct FileError {
    error: ApiError,
    is_the_file: bool,
}

impl FileError {
    fn of_the_file(error: ApiError) -> Self {
        Self {
            error,
            is_the_file: true,
        }
    }

    fn on_the_way(error: ApiError) -> Self {
        Self {
            error,
            is_the_file: false,
        }
    }
}

/// Which file of a release is downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Downloaded {
    Whole,
    Patch,
}

impl Updates {
    pub(super) async fn fetch(
        &self,
        release: &VerifiedRelease,
        platform: &str,
    ) -> Result<(), ApiError> {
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
        let wanted = self.lock().wanted(release);
        if let Some(from) = wanted.patch_from {
            match self
                .fetch_file(&client, release, &wanted.file, platform)
                .await
            {
                Ok(()) => return Ok(()),
                // The way there failed, not the patch: it resumes on the next try.
                Err(FileError {
                    error,
                    is_the_file: false,
                }) => return Err(error),
                Err(FileError { error, .. }) => {
                    tracing::warn!(code = %error.code, %from, version = %release.version, "the patch is not the signed one or not there; downloading the whole update");
                    self.give_up_patch(release);
                }
            }
        }
        self.remove_patches(release).await;
        self.fetch_file(&client, release, &release.whole, platform)
            .await
            .map_err(|failure| failure.error)
    }

    /// Downloads `file` of `release` and records that it verified.
    async fn fetch_file(
        &self,
        client: &ReleaseClient,
        release: &VerifiedRelease,
        file: &ReleaseFile,
        platform: &str,
    ) -> Result<(), FileError> {
        let download = Download {
            client: client.http(),
            url: file.url.clone(),
            target: self.target(release, file),
            size: file.size,
            sha256: file.sha256,
        };
        let progress = |received: u64| self.progressed(received);
        match download.run(&progress).await {
            Ok(()) => {}
            Err(DownloadError::Mismatch(what)) => {
                return Err(FileError::of_the_file(invalid(&format!(
                    "the download's {what} differs"
                ))));
            }
            Err(error @ DownloadError::Missing(_)) => {
                return Err(FileError::of_the_file(failed(&error.to_string())));
            }
            Err(error) => return Err(FileError::on_the_way(failed(&error.to_string()))),
        }
        let record = record(release, file, platform);
        let bytes = serde_json::to_vec(&record)
            .map_err(|error| FileError::on_the_way(crate::errors::api(error)))?;
        let folder = self.folder.join(release.version.to_string());
        crate::auth::write_private(&folder.join(RECORD), &bytes)
            .map_err(|error| FileError::on_the_way(failed(&error.to_string())))
    }

    /// The patch of `release` failed to download: the whole release downloads from the start.
    fn give_up_patch(&self, release: &VerifiedRelease) {
        {
            let mut state = self.lock();
            state.without_patch = Some(release.version);
            if matches!(state.phase, Phase::Downloading { .. }) {
                state.phase = Phase::Downloading { received: 0 };
            }
        }
        self.publish();
    }

    /// Removes what is left of `release`'s patches, whole or partial.
    async fn remove_patches(&self, release: &VerifiedRelease) {
        let paths: Vec<PathBuf> = release
            .patches
            .iter()
            .map(|patch| self.target(release, &patch.file))
            .flat_map(|target| [download::part_path(&target), target])
            .collect();
        let _ = tokio::task::spawn_blocking(move || {
            for path in paths {
                if let Err(error) = std::fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(path = %path.display(), %error, "could not remove a patch");
                }
            }
        })
        .await;
    }

    /// What of this release is already downloaded and was verified: the whole release, or
    /// the patch `wanted` names.
    pub(super) async fn downloaded(
        &self,
        release: &VerifiedRelease,
        wanted: &Wanted,
        platform: &str,
    ) -> Option<Downloaded> {
        let folder = self.folder.join(release.version.to_string());
        let mut candidates = vec![(
            Downloaded::Whole,
            record(release, &release.whole, platform),
            self.target(release, &release.whole),
        )];
        if wanted.patch_from.is_some() {
            candidates.push((
                Downloaded::Patch,
                record(release, &wanted.file, platform),
                self.target(release, &wanted.file),
            ));
        }
        tokio::task::spawn_blocking(move || {
            let Ok(Some(bytes)) = crate::auth::read_private(&folder.join(RECORD), 4096) else {
                return None;
            };
            let found = serde_json::from_slice::<Record>(&bytes).ok()?;
            candidates.into_iter().find_map(|(what, expected, target)| {
                let is_there = found == expected
                    && std::fs::symlink_metadata(&target).is_ok_and(|metadata| {
                        metadata.is_file() && metadata.len() == expected.size
                    });
                is_there.then_some(what)
            })
        })
        .await
        .unwrap_or(None)
    }

    /// Removes downloads of every version but `keep`.
    pub(super) async fn forget_downloads(&self, keep: Option<&Version>) {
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

    pub(super) fn target(&self, release: &VerifiedRelease, file: &ReleaseFile) -> PathBuf {
        self.folder
            .join(release.version.to_string())
            .join(&file.file)
    }
}
