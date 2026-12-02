//! Fetching a release into `<file>.part`, resuming with an HTTP range after an interruption,
//! and accepting it only with exactly the signed size and SHA-256. A mismatch deletes the
//! partial file; a broken connection keeps it for the next attempt.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use url::Url;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DownloadError {
    #[error("the download was interrupted: {0}")]
    Interrupted(String),
    #[error("the download does not match the signed release ({0})")]
    Mismatch(&'static str),
    /// The release site answered 404 or 410: it doesn't have the file.
    #[error("the release site does not have the file ({0})")]
    Missing(StatusCode),
    #[error("could not write the download")]
    Io(#[from] io::Error),
}

pub(crate) struct Download<'a> {
    pub(crate) client: &'a reqwest::Client,
    pub(crate) url: Url,
    /// The finished file; the partial one is next to it with `.part` appended.
    pub(crate) target: PathBuf,
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

impl Download<'_> {
    /// Fetches what is missing and checks the whole file. `progress` gets the bytes held.
    pub(crate) async fn run(
        &self,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<(), DownloadError> {
        let part = part_path(&self.target);
        let (mut hasher, mut held) = hash_existing(&part, self.size).await?;
        progress(held);
        if held < self.size {
            let mut request = self.client.get(self.url.clone());
            if held > 0 {
                request = request.header(RANGE, format!("bytes={held}-"));
            }
            let mut response = request.send().await.map_err(network)?;
            let mut file = match response.status() {
                StatusCode::PARTIAL_CONTENT if held > 0 => {
                    if content_range_start(&response) != Some(held) {
                        return Err(DownloadError::Interrupted("unexpected range".into()));
                    }
                    tokio::fs::OpenOptions::new()
                        .append(true)
                        .open(&part)
                        .await?
                }
                StatusCode::OK => {
                    hasher = Sha256::new();
                    held = 0;
                    create_new(&part).await?
                }
                status @ (StatusCode::NOT_FOUND | StatusCode::GONE) => {
                    return Err(DownloadError::Missing(status));
                }
                status => {
                    return Err(DownloadError::Interrupted(format!(
                        "the server answered {status}"
                    )));
                }
            };
            while let Some(chunk) = response.chunk().await.map_err(network)? {
                if held + chunk.len() as u64 > self.size {
                    drop(file);
                    remove_quietly(&part).await;
                    return Err(DownloadError::Mismatch("size"));
                }
                file.write_all(&chunk).await?;
                hasher.update(&chunk);
                held += chunk.len() as u64;
                progress(held);
            }
            file.sync_all().await?;
            if held < self.size {
                return Err(DownloadError::Interrupted(
                    "the connection ended early".into(),
                ));
            }
        }
        if hasher.finalize().as_slice() != self.sha256 {
            remove_quietly(&part).await;
            return Err(DownloadError::Mismatch("SHA-256"));
        }
        tokio::fs::rename(&part, &self.target).await?;
        Ok(())
    }
}

pub(crate) fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

/// The digest state and length of what is already downloaded; anything longer than the
/// release is discarded.
async fn hash_existing(part: &Path, size: u64) -> Result<(Sha256, u64), DownloadError> {
    let path = part.to_owned();
    let hashed = tokio::task::spawn_blocking(move || -> io::Result<Option<(Sha256, u64)>> {
        let mut file = match cm_platform::open_without_links(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if file.metadata()?.len() > size {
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

fn content_range_start(response: &reqwest::Response) -> Option<u64> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let range = value.strip_prefix("bytes ")?;
    range.split_once('-')?.0.parse().ok()
}

async fn remove_quietly(path: &Path) {
    if let Err(error) = tokio::fs::remove_file(path).await
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), %error, "could not remove a partial update");
    }
}

fn network(error: reqwest::Error) -> DownloadError {
    DownloadError::Interrupted(crate::errors::Chain(&error.without_url()).to_string())
}

/// The SHA-256 of a whole file. Blocking.
pub(crate) fn file_sha256(path: &Path) -> io::Result<([u8; 32], u64)> {
    let mut file = cm_platform::open_without_links(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 20];
    let mut length = 0_u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        length += read as u64;
    }
    Ok((hasher.finalize().into(), length))
}
