//! Where the Linux base image comes from: the release tagged `linux-image-<version>` on the
//! release site, for the version this build pins (`scripts/linux-packages`, compiled in). Its
//! signed component list names the file and digests; nobody needs to be signed in, and the
//! newest image is never asked for.

use cm_proto::{ApiError, ErrorCode};
use cm_vm::image::PinnedImage;
use serde::Deserialize;

use super::manifest::{self, ComponentsPayload};
use crate::auth::signed::Signed;
use crate::releases::{FetchError, ReleaseConfig};

#[cfg(windows)]
const PACKAGES: &str = include_str!("../../../../scripts/linux-packages/amd64.json");
#[cfg(not(windows))]
const PACKAGES: &str = include_str!("../../../../scripts/linux-packages/arm64.json");
/// Larger than any component list.
const MAX_LIST: usize = 256 * 1024;

#[derive(Deserialize)]
struct Packages {
    image: Image,
}

#[derive(Deserialize)]
struct Image {
    version: String,
}

/// The Linux image version this build installs.
pub(crate) fn pinned_version() -> String {
    serde_json::from_str::<Packages>(PACKAGES)
        .expect("the compiled package lock names the image")
        .image
        .version
}

/// The release that carries the image of `version`.
pub(crate) fn release_tag(version: &str) -> String {
    format!("linux-image-{version}")
}

/// The pinned image, as its release's signed component list describes it.
pub(crate) async fn linux_image(releases: &ReleaseConfig) -> Result<PinnedImage, ApiError> {
    let version = pinned_version();
    let tag = release_tag(&version);
    let platform = crate::auth::device::manifest_platform();
    let url = releases
        .download_url(&tag, &format!("components-{platform}.json"))
        .ok_or_else(|| unavailable("this build names no place to download Linux from"))?;
    let body = async { releases.client()?.fetch_small(url, MAX_LIST).await }
        .await
        .map_err(|error| fetch_failed(&error))?;
    let payload: ComponentsPayload = serde_json::from_slice::<Signed>(&body)
        .ok()
        .and_then(|signed| {
            signed
                .open(releases.keys())
                .inspect_err(|error| {
                    tracing::error!(%error, "refused the Linux image's component list");
                })
                .ok()
        })
        .ok_or_else(|| unavailable("the component list could not be verified"))?;
    if payload.platform != platform {
        return Err(unavailable("the component list is for another platform"));
    }
    manifest::linux(&payload.components, &version, |name| {
        releases.download_url(&tag, name)
    })
    .map_err(|error| {
        tracing::error!(%error, "the Linux image's component list can't be used");
        unavailable(&error.to_string())
    })
}

fn fetch_failed(error: &FetchError) -> ApiError {
    let detail = match error {
        FetchError::NotPublished => "the Linux image for this version is not published".into(),
        other => other.to_string(),
    };
    unavailable(&detail)
}

fn unavailable(detail: &str) -> ApiError {
    ApiError::new(
        ErrorCode::DownloadFailed,
        format!("the Linux image could not be found: {detail}"),
    )
    .with_param("detail", detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_a_plain_build_id() {
        let version = pinned_version();
        let (date, build) = version.split_once('-').unwrap();
        assert_eq!(date.len(), 8);
        assert!(date.bytes().all(|byte| byte.is_ascii_digit()));
        assert!(!build.is_empty() && build.bytes().all(|byte| byte.is_ascii_digit()));
        assert_eq!(release_tag(&version), format!("linux-image-{version}"));
    }

    #[tokio::test]
    async fn nothing_is_fetched_without_a_release_site() {
        let error = linux_image(&ReleaseConfig::disabled()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::DownloadFailed);
    }
}
