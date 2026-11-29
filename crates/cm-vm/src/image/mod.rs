//! Debian cloud base image cache under `components/linux/`.
//!
//! Layout: `<version>/{disk.raw, image.json}` plus a `current` file naming
//! the version new instances clone from. Downloads resume from
//! `downloads/<version>.tar.xz.part`; nothing appears under the versioned
//! directory until extraction and verification have finished.
//!
//! The build comes either from Debian's `latest` manifest
//! (`ImageCache::install_latest`) or from a signed component manifest
//! (`ImageCache::install_pinned`).

mod cache;
mod checksums;
mod digest;
mod download;
mod extract;
mod install;
mod manifest;
mod pinned;

use std::io;
use std::path::PathBuf;

use url::Url;

pub use self::cache::ImageCache;
pub use self::digest::{ArchiveDigest, Sha256Digest, Sha512Digest};
pub use self::pinned::PinnedImage;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("cannot create the HTTP client")]
    Client(#[source] reqwest::Error),
    #[error("request to {url} failed")]
    Http {
        url: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("{url} answered with HTTP {status}")]
    Status { url: String, status: u16 },
    #[error("download failed: {0}")]
    Download(String),
    #[error("{what} is larger than {limit} bytes")]
    TooLarge { what: &'static str, limit: u64 },
    #[error("invalid image manifest: {0}")]
    Manifest(String),
    #[error("invalid checksum list: {0}")]
    Checksums(String),
    #[error("checksum mismatch for {file}")]
    ChecksumMismatch { file: String },
    #[error("invalid image archive: {0}")]
    Archive(String),
    #[error("invalid image URL")]
    Url(#[from] url::ParseError),
    #[error("I/O error while {context}")]
    Io {
        context: &'static str,
        #[source]
        source: io::Error,
    },
}

impl ImageError {
    pub(crate) fn io(context: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { context, source }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageProgress {
    Resolving,
    Downloading { received: u64, total: Option<u64> },
    Extracting { written: u64, total: u64 },
    Ready,
}

/// Where images come from. Only the base URL is expected to change (mirrors, tests).
#[derive(Debug, Clone)]
pub struct ImageSource {
    pub base_url: Url,
    pub release: String,
    pub image_name: String,
}

impl Default for ImageSource {
    fn default() -> Self {
        Self {
            base_url: Url::parse("https://cloud.debian.org/images/cloud/")
                .expect("static URL is valid"),
            release: "trixie".into(),
            image_name: Self::native_image_name().into(),
        }
    }
}

impl ImageSource {
    fn native_image_name() -> &'static str {
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            "debian-13-genericcloud-amd64"
        } else {
            "debian-13-genericcloud-arm64"
        }
    }

    fn manifest_url(&self) -> Result<Url, ImageError> {
        Ok(self
            .base_url
            .join(&format!("{}/latest/{}.json", self.release, self.image_name))?)
    }

    fn version_url(&self, version: &str, file: &str) -> Result<Url, ImageError> {
        Ok(self
            .base_url
            .join(&format!("{}/{version}/{file}", self.release))?)
    }
}

/// An installed, verified base disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseImage {
    pub version: String,
    pub disk: PathBuf,
    pub disk_size: u64,
}
