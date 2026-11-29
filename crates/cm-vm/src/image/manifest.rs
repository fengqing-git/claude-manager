//! The `latest/<image>.json` manifest: a Kubernetes-style list whose first
//! item describes the build and whose other items reference uploaded files.

use serde::Deserialize;

use super::ImageError;

/// One published build, pinned to its versioned directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageRelease {
    pub version: String,
    /// Path of the `.tar.xz` relative to the images base URL.
    pub archive_ref: String,
    /// Path of the expanded `.raw`, whose checksum also covers the extracted disk.
    pub raw_ref: Option<String>,
}

impl ImageRelease {
    pub fn archive_file_name(&self) -> &str {
        file_name(&self.archive_ref)
    }

    pub fn raw_file_name(&self) -> Option<&str> {
        self.raw_ref.as_deref().map(file_name)
    }
}

#[derive(Deserialize)]
struct Manifest {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    data: ItemData,
}

#[derive(Deserialize, Default)]
struct ItemData {
    info: Option<BuildInfo>,
    #[serde(rename = "ref")]
    reference: Option<String>,
}

#[derive(Deserialize)]
struct BuildInfo {
    version: String,
}

pub(crate) fn parse(json: &[u8], release: &str) -> Result<ImageRelease, ImageError> {
    let manifest: Manifest = serde_json::from_slice(json)
        .map_err(|error| ImageError::Manifest(format!("not a manifest list: {error}")))?;
    let version = manifest
        .items
        .first()
        .and_then(|item| item.data.info.as_ref())
        .map(|info| info.version.clone())
        .ok_or_else(|| ImageError::Manifest("the first item has no build version".into()))?;
    if !is_valid_version(&version) {
        return Err(ImageError::Manifest(format!(
            "unexpected version {version:?}"
        )));
    }

    let directory = format!("{release}/{version}/");
    let references: Vec<&str> = manifest
        .items
        .iter()
        .filter_map(|item| item.data.reference.as_deref())
        .filter(|reference| is_plain_file_in(reference, &directory))
        .collect();
    let pick = |suffix: &str| {
        references
            .iter()
            .find(|reference| reference.ends_with(suffix))
            .map(|reference| (*reference).to_owned())
    };
    let archive_ref = pick(".tar.xz")
        .ok_or_else(|| ImageError::Manifest(format!("no .tar.xz upload in {directory}")))?;
    Ok(ImageRelease {
        version,
        archive_ref,
        raw_ref: pick(".raw"),
    })
}

/// `YYYYMMDD-N`; also used as a directory name, so nothing else is allowed.
pub(crate) fn is_valid_version(version: &str) -> bool {
    let Some((date, build)) = version.split_once('-') else {
        return false;
    };
    date.len() == 8
        && date.bytes().all(|byte| byte.is_ascii_digit())
        && (1..=8).contains(&build.len())
        && build.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_plain_file_in(reference: &str, directory: &str) -> bool {
    reference
        .strip_prefix(directory)
        .is_some_and(|name| !name.is_empty() && !name.contains('/') && !name.starts_with('.'))
}

fn file_name(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/debian-13-genericcloud-arm64.json");

    #[test]
    fn pins_the_published_build() {
        let release = parse(FIXTURE, "trixie").unwrap();
        assert_eq!(
            release,
            ImageRelease {
                version: "20261001-2618".into(),
                archive_ref:
                    "trixie/20261001-2618/debian-13-genericcloud-arm64-20261001-2618.tar.xz".into(),
                raw_ref: Some(
                    "trixie/20261001-2618/debian-13-genericcloud-arm64-20261001-2618.raw".into()
                ),
            }
        );
        assert_eq!(
            release.archive_file_name(),
            "debian-13-genericcloud-arm64-20261001-2618.tar.xz"
        );
    }

    #[test]
    fn ignores_references_outside_the_version_directory() {
        let json = br#"{"items": [
            {"data": {"info": {"version": "20260101-1"}}},
            {"data": {"ref": "trixie/20260101-1/../../evil.tar.xz"}},
            {"data": {"ref": "bookworm/20260101-1/old.tar.xz"}},
            {"data": {"ref": "trixie/20260101-1/good.tar.xz"}}
        ]}"#;
        let release = parse(json, "trixie").unwrap();
        assert_eq!(release.archive_ref, "trixie/20260101-1/good.tar.xz");
        assert_eq!(release.raw_ref, None);
    }

    #[test]
    fn rejects_versions_that_are_not_plain_build_ids() {
        for version in [
            "latest",
            "../x",
            "20260101",
            "2026010-1",
            "20260101-1/x",
            "",
        ] {
            let json = format!(
                r#"{{"items": [{{"data": {{"info": {{"version": "{version}"}}}}}}, {{"data": {{"ref": "trixie/{version}/a.tar.xz"}}}}]}}"#
            );
            assert!(parse(json.as_bytes(), "trixie").is_err(), "{version}");
        }
    }

    #[test]
    fn rejects_manifest_without_archive() {
        let json = br#"{"items": [{"data": {"info": {"version": "20260101-1"}}}]}"#;
        assert!(matches!(
            parse(json, "trixie"),
            Err(ImageError::Manifest(_))
        ));
    }
}
