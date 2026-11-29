//! Resolving, downloading and installing base images: the newest published
//! build, or exactly the build a signed component manifest pins.
//!
//! Requests go through the system's proxy when one is set (some people reach the
//! release site only that way), except to loopback addresses; what arrives is
//! trusted only once its digest matches. Redirects keep their scheme, number at
//! most five, and go only where [`ImageCache::with_redirect_origins`] allows.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use url::Url;

use super::checksums;
use super::digest::{ArchiveDigest, Sha512Digest};
use super::download::{self, Download, ExpectedSize};
use super::install::{self, ArchiveFacts};
use super::manifest;
use super::{BaseImage, ImageError, ImageProgress, ImageSource, PinnedImage};

/// Outbound requests identify the project only, never the user.
const USER_AGENT: &str = "claude-manager-dev";
const MANIFEST_LIMIT: u64 = 1 << 20;
const CHECKSUMS_LIMIT: u64 = 1 << 20;
const ARCHIVE_LIMIT: u64 = 4 << 30;
const CURRENT_FILE: &str = "current";
const MAX_REDIRECTS: usize = 5;

/// One archive to fetch, verify and unpack as `version`.
struct ArchiveJob {
    version: String,
    url: Url,
    digest: ArchiveDigest,
    size: ExpectedSize,
    raw_digest: Option<Sha512Digest>,
}

pub struct ImageCache {
    components_dir: PathBuf,
    downloads_dir: PathBuf,
    source: ImageSource,
    /// Where downloads may be redirected; empty: anywhere on the same scheme.
    redirect_origins: Vec<Url>,
}

impl ImageCache {
    /// `components_dir` is `components/linux`; `downloads_dir` holds partial files.
    pub fn new(
        components_dir: PathBuf,
        downloads_dir: PathBuf,
        source: ImageSource,
    ) -> Result<Self, ImageError> {
        // Windows x64 disks must never reuse an ARM installation with the same release date.
        #[cfg(windows)]
        let (components_dir, downloads_dir) =
            (components_dir.join("amd64"), downloads_dir.join("amd64"));
        Ok(Self {
            components_dir,
            downloads_dir,
            source,
            redirect_origins: Vec::new(),
        })
    }

    /// Downloads may be redirected only to these origins (scheme, host and port), such as the
    /// hosts a release site hands its files to.
    #[must_use]
    pub fn with_redirect_origins(mut self, origins: Vec<Url>) -> Self {
        self.redirect_origins = origins;
        self
    }

    /// A client for requests that start at `url`. Made for each install, so a proxy set in the
    /// meantime is used.
    fn client(&self, url: &Url) -> Result<reqwest::Client, ImageError> {
        let origins = self.redirect_origins.clone();
        let redirects = reqwest::redirect::Policy::custom(move |attempt| {
            // The first entry is the URL originally requested.
            let initial = attempt.previous().first().map(Url::scheme);
            if initial != Some(attempt.url().scheme()) {
                attempt.error("redirect changes the URL scheme")
            } else if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if !origins.is_empty() && !is_on(attempt.url(), &origins) {
                attempt.error("redirect to a host downloads may not come from")
            } else {
                attempt.follow()
            }
        });
        let mut builder = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(redirects)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60));
        if is_local(url) {
            builder = builder.no_proxy();
        }
        builder.build().map_err(ImageError::Client)
    }

    /// The image new instances should clone, if one is installed.
    pub fn current(&self) -> Result<Option<BaseImage>, ImageError> {
        let version = match std::fs::read_to_string(self.components_dir.join(CURRENT_FILE)) {
            Ok(text) => text.trim().to_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(ImageError::io("reading the current image")(error)),
        };
        if !manifest::is_valid_version(&version) {
            return Err(ImageError::Manifest(format!(
                "current points at {version:?}"
            )));
        }
        self.installed(&version)
    }

    /// Resolves the newest published build and installs it unless it is already present.
    pub async fn install_latest(
        &self,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<BaseImage, ImageError> {
        progress(ImageProgress::Resolving);
        let manifest_url = self.source.manifest_url()?;
        let http = self.client(&manifest_url)?;
        let manifest = self
            .fetch_small(&http, manifest_url, MANIFEST_LIMIT)
            .await?;
        let release = manifest::parse(&manifest, &self.source.release)?;
        if let Some(image) = self.reusable(&release.version) {
            return self.make_current(&release.version, image, progress);
        }

        let sums_url = self.source.version_url(&release.version, "SHA512SUMS")?;
        let sums_text =
            String::from_utf8(self.fetch_small(&http, sums_url, CHECKSUMS_LIMIT).await?)
                .map_err(|_| ImageError::Checksums("not UTF-8".into()))?;
        let sums = checksums::parse(&sums_text)?;
        let archive_digest = *sums.get(release.archive_file_name()).ok_or_else(|| {
            ImageError::Checksums(format!("no entry for {}", release.archive_file_name()))
        })?;
        let raw_digest = release
            .raw_file_name()
            .and_then(|name| sums.get(name))
            .copied();

        let job = ArchiveJob {
            url: self.source.base_url.join(&release.archive_ref)?,
            version: release.version,
            digest: ArchiveDigest::Sha512(archive_digest),
            size: ExpectedSize::AtMost(ARCHIVE_LIMIT),
            raw_digest,
        };
        self.install_archive(job, progress).await
    }

    /// Installs exactly `image` unless that version is already installed and
    /// intact, then makes it current.
    pub async fn install_pinned(
        &self,
        image: &PinnedImage,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<BaseImage, ImageError> {
        image.validate(ARCHIVE_LIMIT)?;
        progress(ImageProgress::Resolving);
        if let Some(installed) = self.reusable(&image.version) {
            return self.make_current(&image.version, installed, progress);
        }
        let job = ArchiveJob {
            version: image.version.clone(),
            url: image.url.clone(),
            digest: image.digest,
            size: ExpectedSize::Exactly(image.size),
            raw_digest: image.raw_sha512,
        };
        self.install_archive(job, progress).await
    }

    /// The intact installation of `version`; a damaged one is reinstalled.
    fn reusable(&self, version: &str) -> Option<BaseImage> {
        match self.installed(version) {
            Ok(image) => image,
            Err(error) => {
                tracing::warn!(%version, %error, "reinstalling a damaged base image");
                None
            }
        }
    }

    async fn install_archive(
        &self,
        job: ArchiveJob,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<BaseImage, ImageError> {
        let archive = self.download_archive(&job, progress).await?;
        let facts = ArchiveFacts {
            version: job.version,
            archive_url: job.url.to_string(),
            archive_digest: job.digest,
            raw_digest: job.raw_digest,
        };
        let image = self.extract(&archive, facts, progress).await?;
        self.set_current(&image.version)?;
        download::remove_file(&archive).await?;
        progress(ImageProgress::Ready);
        Ok(image)
    }

    fn make_current(
        &self,
        version: &str,
        image: BaseImage,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<BaseImage, ImageError> {
        self.set_current(version)?;
        progress(ImageProgress::Ready);
        Ok(image)
    }

    async fn download_archive(
        &self,
        job: &ArchiveJob,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<PathBuf, ImageError> {
        install::create_dir(&self.downloads_dir)?;
        let archive = self.downloads_dir.join(format!("{}.tar.xz", job.version));
        if tokio::fs::try_exists(&archive).await.unwrap_or(false) {
            if download::verify_file(&archive, job.digest, job.size).await? {
                return Ok(archive);
            }
            download::remove_file(&archive).await?;
        }
        let part = self
            .downloads_dir
            .join(format!("{}.tar.xz.part", job.version));
        let http = self.client(&job.url)?;
        Download {
            client: &http,
            url: job.url.clone(),
            part_path: part.clone(),
            expected: job.digest,
            size: job.size,
        }
        .run(progress)
        .await?;
        tokio::fs::rename(&part, &archive)
            .await
            .map_err(ImageError::io("keeping the verified download"))?;
        Ok(archive)
    }

    async fn extract(
        &self,
        archive: &Path,
        facts: ArchiveFacts,
        progress: &(dyn Fn(ImageProgress) + Send + Sync),
    ) -> Result<BaseImage, ImageError> {
        let archive = archive.to_owned();
        let components_dir = self.components_dir.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let worker = tokio::task::spawn_blocking(move || {
            install::install(&archive, &components_dir, facts, &|written, total| {
                let _ = sender.send(ImageProgress::Extracting { written, total });
            })
        });
        while let Some(update) = receiver.recv().await {
            progress(update);
        }
        worker
            .await
            .map_err(|error| ImageError::io("extracting the base image")(error.into()))?
    }

    fn installed(&self, version: &str) -> Result<Option<BaseImage>, ImageError> {
        install::read_installed(&self.components_dir, version)
    }

    fn set_current(&self, version: &str) -> Result<(), ImageError> {
        let temporary = self.components_dir.join(format!(".{CURRENT_FILE}.tmp"));
        std::fs::write(&temporary, format!("{version}\n"))
            .map_err(ImageError::io("recording the current image"))?;
        std::fs::rename(&temporary, self.components_dir.join(CURRENT_FILE))
            .map_err(ImageError::io("recording the current image"))
    }

    async fn fetch_small(
        &self,
        http: &reqwest::Client,
        url: Url,
        limit: u64,
    ) -> Result<Vec<u8>, ImageError> {
        let mut response = http
            .get(url.clone())
            .send()
            .await
            .map_err(download::http_error(&url))?;
        if !response.status().is_success() {
            return Err(ImageError::Status {
                url: url.to_string(),
                status: response.status().as_u16(),
            });
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(download::http_error(&url))? {
            if body.len() as u64 + chunk.len() as u64 > limit {
                return Err(ImageError::TooLarge {
                    what: "metadata file",
                    limit,
                });
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

/// Whether `url` lies on one of `origins`, without credentials.
fn is_on(url: &Url, origins: &[Url]) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && origins.iter().any(|origin| {
            origin.scheme() == url.scheme()
                && origin.host() == url.host()
                && origin.port_or_known_default() == url.port_or_known_default()
        })
}

/// This computer: never through a proxy.
fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_origins_match_exactly() {
        let origins = [Url::parse("https://release-assets.githubusercontent.com/").unwrap()];
        let on = |text: &str| is_on(&Url::parse(text).unwrap(), &origins);
        assert!(on("https://release-assets.githubusercontent.com/a?sig=1"));
        assert!(!on("http://release-assets.githubusercontent.com/a"));
        assert!(!on("https://release-assets.githubusercontent.com:8443/a"));
        assert!(!on("https://evil.example/a"));
        assert!(!on("https://user@release-assets.githubusercontent.com/a"));
        assert!(is_local(&Url::parse("http://127.0.0.1:1/").unwrap()));
        assert!(is_local(&Url::parse("http://[::1]:1/").unwrap()));
        assert!(!is_local(&Url::parse("https://github.com/").unwrap()));
    }
}
