//! Resumable, checksum-verified HTTP downloads.

use std::io::Read;
use std::path::{Path, PathBuf};

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use tokio::io::AsyncWriteExt;
use url::Url;

use super::digest::{ArchiveDigest, DigestHasher};
use super::{ImageError, ImageProgress};

const PROGRESS_STEP: u64 = 1 << 20;

/// How long the downloaded file may or must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExpectedSize {
    AtMost(u64),
    /// Any other length means the server holds a different file.
    Exactly(u64),
}

impl ExpectedSize {
    fn limit(self) -> u64 {
        match self {
            Self::AtMost(limit) | Self::Exactly(limit) => limit,
        }
    }

    fn exact(self) -> Option<u64> {
        match self {
            Self::AtMost(_) => None,
            Self::Exactly(size) => Some(size),
        }
    }

    fn admits(self, length: u64) -> bool {
        self.exact().is_none_or(|size| size == length)
    }
}

pub(crate) struct Download<'a> {
    pub client: &'a reqwest::Client,
    pub url: Url,
    /// Partial data lives here between attempts.
    pub part_path: PathBuf,
    pub expected: ArchiveDigest,
    pub size: ExpectedSize,
}

impl Download<'_> {
    /// Fetches into `part_path`, resuming from whatever an earlier attempt
    /// left there. A checksum mismatch deletes the partial file, and so does
    /// any sign that the server's file is not exactly `ExpectedSize::Exactly`.
    pub(crate) async fn run(
        &self,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<(), ImageError> {
        let limit = self.size.limit();
        let (mut hasher, mut received) = hash_existing(&self.part_path, self.expected).await?;
        if received > limit {
            remove_file(&self.part_path).await?;
            (hasher, received) = (self.expected.hasher(), 0);
        }
        if received > 0 && self.size.exact() == Some(received) {
            return self.finish(hasher, received).await;
        }

        let mut request = self.client.get(self.url.clone());
        if received > 0 {
            request = request.header(RANGE, format!("bytes={received}-"));
        }
        let mut response = request.send().await.map_err(http_error(&self.url))?;
        let total = match response.status() {
            StatusCode::PARTIAL_CONTENT if received > 0 => {
                let (start, total) = parse_content_range(&response)
                    .ok_or_else(|| ImageError::Download("malformed Content-Range".into()))?;
                if start != received {
                    return Err(ImageError::Download(format!(
                        "server resumed at {start} instead of {received}"
                    )));
                }
                total
            }
            StatusCode::OK => {
                if received > 0 {
                    tracing::info!(
                        received,
                        "server ignored the range request; restarting download"
                    );
                    (hasher, received) = (self.expected.hasher(), 0);
                }
                response.content_length()
            }
            // Nothing left to fetch: the partial file may already be complete.
            StatusCode::RANGE_NOT_SATISFIABLE if received > 0 => {
                return self.finish(hasher, received).await;
            }
            status => {
                return Err(ImageError::Status {
                    url: self.url.to_string(),
                    status: status.as_u16(),
                });
            }
        };
        let total = match (self.size, total) {
            (_, Some(total)) if total > limit => return self.oversized().await,
            (ExpectedSize::Exactly(size), Some(total)) if total != size => {
                return self.discard(short_archive(total, size)).await;
            }
            (ExpectedSize::Exactly(size), _) => Some(size),
            (ExpectedSize::AtMost(_), total) => total,
        };

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(received > 0)
            .truncate(received == 0)
            .open(&self.part_path)
            .await
            .map_err(ImageError::io("opening the partial download"))?;
        let mut reported = received;
        progress(ImageProgress::Downloading { received, total });
        while let Some(chunk) = response.chunk().await.map_err(http_error(&self.url))? {
            received += chunk.len() as u64;
            if received > limit {
                drop(file);
                return self.oversized().await;
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(ImageError::io("writing the download"))?;
            if received - reported >= PROGRESS_STEP {
                reported = received;
                progress(ImageProgress::Downloading { received, total });
            }
        }
        file.sync_all()
            .await
            .map_err(ImageError::io("flushing the download"))?;
        drop(file);
        progress(ImageProgress::Downloading { received, total });
        self.finish(hasher, received).await
    }

    async fn finish(&self, hasher: DigestHasher, received: u64) -> Result<(), ImageError> {
        if let Some(size) = self.size.exact()
            && received != size
        {
            return self.discard(short_archive(received, size)).await;
        }
        if hasher.matches(self.expected) {
            return Ok(());
        }
        self.discard(ImageError::ChecksumMismatch {
            file: self
                .url
                .path()
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned(),
        })
        .await
    }

    async fn oversized(&self) -> Result<(), ImageError> {
        let error = ImageError::TooLarge {
            what: "image archive",
            limit: self.size.limit(),
        };
        match self.size {
            ExpectedSize::AtMost(_) => Err(error),
            ExpectedSize::Exactly(_) => self.discard(error).await,
        }
    }

    async fn discard(&self, error: ImageError) -> Result<(), ImageError> {
        remove_file(&self.part_path).await?;
        Err(error)
    }
}

fn short_archive(actual: u64, expected: u64) -> ImageError {
    ImageError::Download(format!(
        "image archive has {actual} bytes instead of {expected}"
    ))
}

/// Re-hashes a previous attempt's bytes so the final digest covers the whole file.
async fn hash_existing(
    path: &Path,
    expected: ArchiveDigest,
) -> Result<(DigestHasher, u64), ImageError> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut hasher = expected.hasher();
        let mut file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok((hasher, 0)),
            Err(error) => return Err(ImageError::io("opening the partial download")(error)),
        };
        let mut buffer = vec![0u8; 1 << 20];
        let mut length = 0u64;
        loop {
            let count = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(ImageError::io("reading the partial download")(error)),
            };
            hasher.update(&buffer[..count]);
            length += count as u64;
        }
        Ok((hasher, length))
    })
    .await
    .map_err(|error| ImageError::io("hashing the partial download")(error.into()))?
}

/// Verifies a complete file against its digest and, when known, its exact size.
pub(crate) async fn verify_file(
    path: &Path,
    expected: ArchiveDigest,
    size: ExpectedSize,
) -> Result<bool, ImageError> {
    // Skips hashing a file whose length already rules it out.
    if tokio::fs::metadata(path)
        .await
        .is_ok_and(|metadata| !size.admits(metadata.len()))
    {
        return Ok(false);
    }
    let (hasher, length) = hash_existing(path, expected).await?;
    Ok(size.admits(length) && hasher.matches(expected))
}

/// `bytes <start>-<end>/<total>` → (start, total).
fn parse_content_range(response: &reqwest::Response) -> Option<(u64, Option<u64>)> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (start, _end) = range.split_once('-')?;
    let total = if total == "*" {
        None
    } else {
        Some(total.parse().ok()?)
    };
    Some((start.parse().ok()?, total))
}

pub(crate) async fn remove_file(path: &Path) -> Result<(), ImageError> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(ImageError::io("removing a stale download")(error))
        }
        _ => Ok(()),
    }
}

pub(crate) fn http_error(url: &Url) -> impl Fn(reqwest::Error) -> ImageError + '_ {
    move |source| ImageError::Http {
        url: url.to_string(),
        source,
    }
}
