//! The installed layout under `components/linux`: one directory per version
//! holding `disk.raw` (read-only) and `image.json`. A version directory only
//! ever appears complete, by renaming a staging directory into place.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::digest::{ArchiveDigest, Sha512Digest};
use super::extract;
use super::{BaseImage, ImageError};

const DISK_FILE: &str = "disk.raw";
const INFO_FILE: &str = "image.json";
const DISK_LIMIT: u64 = 64 << 30;

#[derive(Debug, Serialize, Deserialize)]
struct ImageInfo {
    version: String,
    archive_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_sha512: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    archive_sha256: Option<String>,
    raw_sha512: String,
    raw_checksum_verified: bool,
    disk_size: u64,
}

/// What is known about a verified archive before it is unpacked.
pub(super) struct ArchiveFacts {
    pub version: String,
    pub archive_url: String,
    pub archive_digest: ArchiveDigest,
    pub raw_digest: Option<Sha512Digest>,
}

/// Blocking. Unpacks `archive` into a staging directory, checks the expanded
/// disk against `raw_digest`, and moves the result into `<version>/`.
pub(super) fn install(
    archive: &Path,
    components_dir: &Path,
    facts: ArchiveFacts,
    progress: &dyn Fn(u64, u64),
) -> Result<BaseImage, ImageError> {
    let staging = components_dir.join(format!(".staging-{}", facts.version));
    let result = install_via(
        archive,
        &staging,
        &components_dir.join(&facts.version),
        facts,
        progress,
    );
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

fn install_via(
    archive: &Path,
    staging: &Path,
    target: &Path,
    facts: ArchiveFacts,
    progress: &dyn Fn(u64, u64),
) -> Result<BaseImage, ImageError> {
    remove_dir_if_present(staging)?;
    create_dir(staging)?;
    let disk = staging.join(DISK_FILE);
    let extracted = extract::extract_disk(archive, &disk, DISK_LIMIT, progress)?;
    let raw_checksum_verified = match facts.raw_digest {
        Some(expected) if expected != extracted.digest => {
            return Err(ImageError::ChecksumMismatch {
                file: DISK_FILE.into(),
            });
        }
        Some(_) => true,
        None => false,
    };
    let mut permissions = std::fs::metadata(&disk)
        .map_err(ImageError::io("inspecting extracted disk"))?
        .permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&disk, permissions)
        .map_err(ImageError::io("protecting the base disk"))?;
    let (archive_sha512, archive_sha256) = match facts.archive_digest {
        ArchiveDigest::Sha512(digest) => (Some(digest.to_string()), None),
        ArchiveDigest::Sha256(digest) => (None, Some(digest.to_string())),
    };
    let info = ImageInfo {
        version: facts.version.clone(),
        archive_url: facts.archive_url,
        archive_sha512,
        archive_sha256,
        raw_sha512: extracted.digest.to_string(),
        raw_checksum_verified,
        disk_size: extracted.size,
    };
    let json = serde_json::to_vec_pretty(&info)
        .map_err(|error| ImageError::io("encoding image.json")(error.into()))?;
    std::fs::write(staging.join(INFO_FILE), json).map_err(ImageError::io("writing image.json"))?;
    remove_dir_if_present(target)?;
    std::fs::rename(staging, target).map_err(ImageError::io("installing the base image"))?;
    Ok(BaseImage {
        version: facts.version,
        disk: target.join(DISK_FILE),
        disk_size: extracted.size,
    })
}

/// The installed image for `version`, or `None` if it was never installed.
/// A present but damaged installation is an error.
pub(super) fn read_installed(
    components_dir: &Path,
    version: &str,
) -> Result<Option<BaseImage>, ImageError> {
    let directory = components_dir.join(version);
    let info = match std::fs::read(directory.join(INFO_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ImageError::io("reading image.json")(error)),
    };
    let info: ImageInfo = serde_json::from_slice(&info)
        .map_err(|error| ImageError::Manifest(format!("unreadable image.json: {error}")))?;
    let disk = directory.join(DISK_FILE);
    let metadata = std::fs::metadata(&disk).map_err(ImageError::io("inspecting the base disk"))?;
    if metadata.len() != info.disk_size {
        return Err(ImageError::Archive(format!(
            "{} has the wrong size",
            disk.display()
        )));
    }
    Ok(Some(BaseImage {
        version: info.version,
        disk,
        disk_size: info.disk_size,
    }))
}

pub(super) fn create_dir(path: &Path) -> Result<(), ImageError> {
    std::fs::create_dir_all(path).map_err(ImageError::io("creating the image directories"))
}

fn remove_dir_if_present(path: &Path) -> Result<(), ImageError> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(ImageError::io("removing a stale image directory")(error))
        }
        _ => Ok(()),
    }
}
