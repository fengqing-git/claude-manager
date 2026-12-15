//! Fetching a file the server lists with its size and SHA-256 into `<name>.part`, resuming with
//! an HTTP range after an interruption, and accepting it only with exactly that size and hash.
//! Delivered copies go to `<data>/deliveries/<id>.cmaccount`: local names come from the
//! delivery's checked UUID alone, never from what the server calls the file. The plugin store's
//! packages come the same way (`crate::app_store`).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use reqwest::StatusCode;
use reqwest::header::CONTENT_RANGE;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::wire::Delivery;
use crate::auth::Auth;

/// How long one read may wait before the download counts as interrupted.
const STALL: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub(crate) enum DownloadError {
    /// The connection broke or the server could not be reached; the partial file stays.
    #[error("the download was interrupted")]
    Interrupted(#[source] Option<ApiError>),
    /// The server refused the download.
    #[error("the server refused the download")]
    Refused(#[source] ApiError),
    /// What arrived is not what the server listed; the partial file is gone.
    #[error("the download does not match what was listed ({0})")]
    Mismatch(&'static str),
    #[error("could not write the download")]
    Io(#[from] io::Error),
}

/// Where deliveries are downloaded.
#[derive(Debug, Clone)]
pub(super) struct Files {
    folder: PathBuf,
}

impl Files {
    pub(super) fn new(data_dir: &Path) -> Self {
        Self {
            folder: data_dir.join("deliveries"),
        }
    }

    pub(super) fn archive(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.cmaccount"))
    }

    fn part(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.cmaccount.part"))
    }

    /// Removes both files of a delivery.
    pub(super) async fn remove(&self, id: &str) {
        remove_quietly(&self.archive(id)).await;
        remove_quietly(&self.part(id)).await;
    }

    /// Removes every file but those of `keep`: deliveries no longer listed leave nothing.
    pub(super) async fn keep_only(&self, keep: &[String]) {
        let folder = self.folder.clone();
        let keep = keep.to_vec();
        let stale = tokio::task::spawn_blocking(move || -> io::Result<Vec<PathBuf>> {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(error) => return Err(error),
            };
            let mut stale = Vec::new();
            for entry in entries.take(1000) {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = name.split('.').next().unwrap_or_default();
                if !keep.iter().any(|kept| kept == id) {
                    stale.push(entry.path());
                }
            }
            Ok(stale)
        })
        .await;
        if let Ok(Ok(stale)) = stale {
            for path in stale {
                remove_quietly(&path).await;
            }
        }
    }
}

/// A file to download: where the server has it, where it goes, and what it must be.
pub(crate) struct Wanted {
    /// On the app's own server.
    pub(crate) path: String,
    /// The finished file, in a private folder made when missing.
    pub(crate) target: PathBuf,
    /// What has arrived so far, in the same folder.
    pub(crate) part: PathBuf,
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

/// Downloads what is missing of `delivery` and checks the whole file; `progress` gets the bytes
/// held. Returns the verified copy's path.
pub(super) async fn fetch(
    auth: &Auth,
    files: &Files,
    delivery: &Delivery,
    progress: &(dyn Fn(u64) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    let wanted = Wanted {
        path: format!("/v1/deliveries/{}/file", delivery.id),
        target: files.archive(&delivery.id),
        part: files.part(&delivery.id),
        size: delivery.size,
        sha256: delivery.sha256,
    };
    fetch_file(auth, &wanted, progress).await
}

/// Downloads what is missing of `wanted` and checks the whole file; `progress` gets the bytes
/// held. Returns the verified file's path.
pub(crate) async fn fetch_file(
    auth: &Auth,
    wanted: &Wanted,
    progress: &(dyn Fn(u64) + Send + Sync),
) -> Result<PathBuf, DownloadError> {
    let folder = wanted
        .target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?
        .to_owned();
    tokio::task::spawn_blocking(move || cm_platform::create_private_dir(&folder))
        .await
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    let target = wanted.target.clone();
    let part = &wanted.part;
    // A file verified before (its use had to wait) is checked again rather than fetched.
    let (verified, size) = hash_existing(&target, wanted.size).await?;
    if size == wanted.size && verified.finalize().as_slice() == wanted.sha256 {
        progress(size);
        return Ok(target);
    }
    remove_quietly(&target).await;
    let (mut hasher, mut held) = hash_existing(part, wanted.size).await?;
    progress(held);
    if held < wanted.size {
        let mut response = match auth.authed_stream(&wanted.path, held).await {
            Ok(response) => response,
            Err(error) if is_transient(&error) => {
                return Err(DownloadError::Interrupted(Some(error)));
            }
            Err(error) => return Err(DownloadError::Refused(error)),
        };
        let mut file = match response.status() {
            StatusCode::PARTIAL_CONTENT if held > 0 => {
                if content_range_start(&response) != Some(held) {
                    return Err(DownloadError::Interrupted(None));
                }
                open_append(part).await?
            }
            StatusCode::OK => {
                hasher = Sha256::new();
                held = 0;
                create_new(part).await?
            }
            _ => return Err(DownloadError::Interrupted(None)),
        };
        loop {
            let chunk = match tokio::time::timeout(STALL, response.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None)) => break,
                Ok(Err(_)) | Err(_) => {
                    file.sync_all().await?;
                    return Err(DownloadError::Interrupted(None));
                }
            };
            if held + chunk.len() as u64 > wanted.size {
                drop(file);
                remove_quietly(part).await;
                return Err(DownloadError::Mismatch("size"));
            }
            file.write_all(&chunk).await?;
            hasher.update(&chunk);
            held += chunk.len() as u64;
            progress(held);
        }
        file.sync_all().await?;
        if held < wanted.size {
            return Err(DownloadError::Interrupted(None));
        }
    }
    if hasher.finalize().as_slice() != wanted.sha256 {
        remove_quietly(part).await;
        return Err(DownloadError::Mismatch("SHA-256"));
    }
    tokio::fs::rename(part, &target).await?;
    Ok(target)
}

/// Not reaching the server, or its gateway failing, is tried again later; a refusal is not.
fn is_transient(error: &ApiError) -> bool {
    matches!(
        error.code,
        ErrorCode::ServerUnreachable | ErrorCode::RateLimited | ErrorCode::Internal
    )
}

/// The digest state and length of what is already downloaded; anything longer than the
/// delivery, or not a plain file, is discarded.
async fn hash_existing(part: &Path, size: u64) -> Result<(Sha256, u64), DownloadError> {
    let path = part.to_owned();
    let hashed = tokio::task::spawn_blocking(move || -> io::Result<Option<(Sha256, u64)>> {
        let mut file = match cm_platform::open_without_links(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > size {
            return Ok(None);
        }
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 1 << 20];
        let mut held = 0_u64;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                return Ok(Some((hasher, held)));
            }
            hasher.update(&buffer[..read]);
            held += read as u64;
        }
    })
    .await
    .map_err(io::Error::other)??;
    match hashed {
        Some(state) => Ok(state),
        None => {
            remove_quietly(part).await;
            Ok((Sha256::new(), 0))
        }
    }
}

async fn create_new(path: &Path) -> io::Result<tokio::fs::File> {
    remove_quietly(path).await;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path).await
}

/// Opens the partial file to add to it, refusing a link put in its place.
async fn open_append(path: &Path) -> io::Result<tokio::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT
        options.custom_flags(0x0020_0000);
    }
    let path = path.to_owned();
    let file = tokio::task::spawn_blocking(move || options.open(path))
        .await
        .map_err(io::Error::other)??;
    Ok(tokio::fs::File::from_std(file))
}

fn content_range_start(response: &reqwest::Response) -> Option<u64> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let range = value.strip_prefix("bytes ")?;
    range.split_once('-')?.0.parse().ok()
}

async fn remove_quietly(path: &Path) {
    if let Err(error) = tokio::fs::remove_file(path).await
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "could not remove a download");
    }
}
