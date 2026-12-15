//! Packages (`docs/app-store.md`〈簽章文件〉〈下載〉): the signed document of a version, checked
//! with the store's keys before anything is read from it, and its zip, downloaded from the app's
//! own server by a path made from the document's hash and kept only with the document's size and
//! SHA-256.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use serde::Deserialize;

use super::AppStore;
use super::document::PackageDocument;
use super::handlers::unavailable;
use super::server::{About, invalid};
use super::text::is_slug;
use crate::auth::client::Call;
use crate::auth::signed::{Signed, SignedError};
use crate::auth::{SignatureError, errors_unreachable};
use crate::delivery::download::{self, DownloadError, Wanted};
use crate::errors::Chain;
use crate::update::version::Version;

/// The answer of `…/package`: the envelope, at most 2 MiB of JSON, and where its file is.
const ANSWER_LIMIT: usize = 3 * 1024 * 1024;
/// How many times a broken download goes on before it gives up.
const RESUMES: u32 = 3;

/// A package whose signed document verified with the store's keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StorePackage {
    /// The envelope as the store gave it, to keep beside the installed plugin and check again
    /// with [`AppStore::verify`].
    pub(crate) envelope: Signed,
    pub(crate) document: PackageDocument,
}

impl StorePackage {
    /// What `plugin.preview` shows and `plugin.install` names: the zip's SHA-256.
    pub(crate) fn id(&self) -> &str {
        &self.document.package.sha256
    }
}

#[derive(Deserialize)]
struct Answer {
    document: Signed,
    size: u64,
    sha256: String,
}

impl AppStore {
    /// The signed package of `slug`: its current version, or the newest build of `version`.
    /// The signature is checked with the store's keys before anything is read, and the
    /// document must be of `slug` (and `version`).
    pub(crate) async fn package(
        &self,
        slug: &str,
        version: Option<&str>,
    ) -> Result<StorePackage, ApiError> {
        if !is_slug(slug) {
            return Err(invalid("slug"));
        }
        if version.is_some_and(|version| Version::parse(version).is_none()) {
            return Err(invalid("version"));
        }
        if !self.installable() {
            return Err(cannot_install());
        }
        let path = match version {
            Some(version) => format!("/v1/store/plugins/{slug}/package?version={version}"),
            None => format!("/v1/store/plugins/{slug}/package"),
        };
        let bytes = self
            .ask(Call::get(path).limit(ANSWER_LIMIT), About::plugin(slug))
            .await?;
        let answer: Answer =
            serde_json::from_slice(&bytes).map_err(|_| invalid_package("answer"))?;
        let document = self.verify(&answer.document)?;
        if document.slug != slug {
            return Err(invalid_package("slug"));
        }
        if version.is_some_and(|version| version != document.version) {
            return Err(invalid_package("version"));
        }
        if answer.size != document.package.size || answer.sha256 != document.package.sha256 {
            return Err(invalid_package("differs"));
        }
        Ok(StorePackage {
            envelope: answer.document,
            document,
        })
    }

    /// Checks an envelope with the store's keys, as when it is fetched or an installed plugin
    /// starts, and the document in it.
    pub(crate) fn verify(&self, envelope: &Signed) -> Result<PackageDocument, ApiError> {
        if !self.installable() {
            return Err(cannot_install());
        }
        let document: PackageDocument = envelope
            .open_store_package(&self.keys)
            .map_err(|error| invalid_package(signature_reason(&error)))?;
        document.check().map_err(invalid_package)?;
        Ok(document)
    }

    /// Downloads a package's zip into `folder` as `<sha256>.zip`, going on from what an earlier
    /// try left there, and keeps it only with the size and SHA-256 of its signed document.
    /// Only the app's own server is asked, by a path made from the hash. `progress` hears the
    /// bytes held and the total.
    #[allow(dead_code, reason = "installing and updating calls it")]
    pub(crate) async fn download(
        &self,
        package: &StorePackage,
        folder: &Path,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<PathBuf, ApiError> {
        self.check_open()?;
        let file = &package.document.package;
        let sha256 = hex_bytes(&file.sha256).ok_or_else(|| invalid_package("package"))?;
        let wanted = Wanted {
            path: format!("/v1/store/packages/{}.zip", file.sha256),
            target: folder.join(format!("{}.zip", file.sha256)),
            part: folder.join(format!("{}.zip.part", file.sha256)),
            size: file.size,
            sha256,
        };
        let total = file.size;
        let held = |held: u64| progress(held, total);
        let mut resumes = 0;
        loop {
            match download::fetch_file(&self.auth, &wanted, &held).await {
                Ok(path) => return Ok(path),
                Err(DownloadError::Interrupted(_)) if resumes < RESUMES => {
                    resumes += 1;
                    tokio::time::sleep(Duration::from_secs(2 * u64::from(resumes))).await;
                }
                Err(DownloadError::Interrupted(error)) => {
                    return Err(error.unwrap_or_else(errors_unreachable));
                }
                Err(DownloadError::Refused(error)) => return Err(error),
                Err(DownloadError::Mismatch(what)) => {
                    tracing::warn!(slug = %package.document.slug, what, "a package's zip is not what its document says");
                    return Err(invalid_package(if what == "size" {
                        "size"
                    } else {
                        "sha256"
                    }));
                }
                Err(DownloadError::Io(error)) => {
                    return Err(ApiError::internal(format!(
                        "could not save the package: {}",
                        Chain(&error)
                    )));
                }
            }
        }
    }
}

/// A build for a server without the store's keys installs nothing from it.
fn cannot_install() -> ApiError {
    unavailable("plugin.install")
}

/// The package or its document failed a check: `reason` is for logs.
pub(super) fn invalid_package(reason: &str) -> ApiError {
    ApiError::new(
        ErrorCode::PluginPackageInvalid,
        format!("the package did not pass its checks ({reason})"),
    )
    .with_param("reason", reason)
}

fn signature_reason(error: &SignedError) -> &'static str {
    match error {
        SignedError::Malformed => "malformed",
        SignedError::Signature(SignatureError::UnknownKey) => "unknownKey",
        SignedError::Signature(SignatureError::Mismatch) => "signature",
        SignedError::Version(_) => "documentVersion",
        SignedError::Kind(_) => "kind",
    }
}

fn hex_bytes(text: &str) -> Option<[u8; 32]> {
    let mut bytes = [0_u8; 32];
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_read_as_bytes() {
        let hash = "bc4a71180870f7945155fbb02f4b0a2e3faa2a62d6d31b7039013055ed19869a";
        let bytes = hex_bytes(hash).unwrap();
        assert_eq!(bytes[0], 0xbc);
        assert_eq!(bytes[31], 0x9a);
        assert_eq!(hex_bytes(&hash[1..]), None);
        assert_eq!(hex_bytes(&"zz".repeat(32)), None);
    }

    #[test]
    fn package_errors_name_their_reason() {
        let error = invalid_package("signature");
        assert_eq!(error.code, ErrorCode::PluginPackageInvalid);
        assert_eq!(error.param("reason"), Some("signature"));
        assert_eq!(
            signature_reason(&SignedError::Signature(SignatureError::UnknownKey)),
            "unknownKey"
        );
        assert_eq!(cannot_install().code, ErrorCode::Unavailable);
    }
}
