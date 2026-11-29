//! A base image build named exactly by a signed component manifest, as
//! opposed to whatever Debian currently calls `latest`.

use url::{Host, Url};

use super::digest::{ArchiveDigest, Sha512Digest};
use super::{ImageError, manifest};

/// One build of the base image as a signed component manifest names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedImage {
    /// `YYYYMMDD-N`; also the installed directory name.
    pub version: String,
    /// `https`, or plain `http` to a loopback address (tests).
    pub url: Url,
    /// Of the `.tar.xz` archive: SHA-512 (what Debian publishes) or SHA-256.
    pub digest: ArchiveDigest,
    /// Exact archive size in bytes.
    pub size: u64,
    /// Of the expanded `disk.raw`, when the manifest names one.
    pub raw_sha512: Option<Sha512Digest>,
}

impl PinnedImage {
    /// Rejects anything unsafe to fetch or install, before any I/O happens.
    pub(super) fn validate(&self, archive_limit: u64) -> Result<(), ImageError> {
        if !manifest::is_valid_version(&self.version) {
            return Err(ImageError::Manifest(format!(
                "unexpected version {:?}",
                self.version
            )));
        }
        check_url(&self.url)?;
        if self.size == 0 {
            return Err(ImageError::Manifest("the archive size is zero".into()));
        }
        if self.size > archive_limit {
            return Err(ImageError::TooLarge {
                what: "image archive",
                limit: archive_limit,
            });
        }
        Ok(())
    }
}

fn check_url(url: &Url) -> Result<(), ImageError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ImageError::Manifest(
            "the archive URL carries credentials".into(),
        ));
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback(url) => Ok(()),
        "http" => Err(ImageError::Manifest(
            "plain HTTP is only allowed to a loopback address".into(),
        )),
        scheme => Err(ImageError::Manifest(format!(
            "unsupported archive URL scheme {scheme:?}"
        ))),
    }
}

/// Literal loopback addresses only: a name could resolve anywhere.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        Some(Host::Domain(_)) | None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 1 << 30;

    fn pinned(url: &str) -> PinnedImage {
        PinnedImage {
            version: "20260101-7".into(),
            url: Url::parse(url).unwrap(),
            digest: ArchiveDigest::Sha256("00".repeat(32).parse().unwrap()),
            size: 1024,
            raw_sha512: None,
        }
    }

    #[test]
    fn accepts_https_and_loopback_http() {
        for url in [
            "https://example.com/a.tar.xz",
            "http://127.0.0.1:8080/a.tar.xz",
            "http://127.1.2.3/a.tar.xz",
            "http://[::1]:8080/a.tar.xz",
        ] {
            assert!(pinned(url).validate(LIMIT).is_ok(), "{url}");
        }
    }

    #[test]
    fn rejects_unsafe_urls() {
        for url in [
            "http://example.com/a.tar.xz",
            "http://localhost/a.tar.xz",
            "http://10.0.0.1/a.tar.xz",
            "http://[::ffff:127.0.0.1]/a.tar.xz",
            "ftp://example.com/a.tar.xz",
            "file:///tmp/a.tar.xz",
            "https://user:secret@example.com/a.tar.xz",
            "https://user@example.com/a.tar.xz",
        ] {
            assert!(
                matches!(pinned(url).validate(LIMIT), Err(ImageError::Manifest(_))),
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_versions_that_are_not_plain_build_ids() {
        for version in ["latest", "../20260101-7", "20260101-7/x", ""] {
            let image = PinnedImage {
                version: version.into(),
                ..pinned("https://example.com/a.tar.xz")
            };
            assert!(
                matches!(image.validate(LIMIT), Err(ImageError::Manifest(_))),
                "{version}"
            );
        }
    }

    #[test]
    fn bounds_the_archive_size() {
        let base = pinned("https://example.com/a.tar.xz");
        let at_limit = PinnedImage {
            size: LIMIT,
            ..base.clone()
        };
        assert!(at_limit.validate(LIMIT).is_ok());
        let over = PinnedImage {
            size: LIMIT + 1,
            ..base.clone()
        };
        assert!(matches!(
            over.validate(LIMIT),
            Err(ImageError::TooLarge { .. })
        ));
        let empty = PinnedImage { size: 0, ..base };
        assert!(matches!(
            empty.validate(LIMIT),
            Err(ImageError::Manifest(_))
        ));
    }
}
