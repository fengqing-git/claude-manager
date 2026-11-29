//! The signed component list a Linux image release carries (`components-<platform>.json`,
//! `typ: "components"`, signed with the release key): which image to install, from where, with
//! which digests. The image must be the version this build pins, in that same release; the
//! download is checked against the strongest digest given, and one without any is refused.
//! Components of other kinds are ignored.

use std::collections::BTreeMap;

use cm_vm::image::{ArchiveDigest, PinnedImage, Sha256Digest, Sha512Digest};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::auth::signed::Versioned;

const LINUX: &str = "linux-image";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComponentsPayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) platform: String,
    /// The list's own version, set by whoever published it.
    pub(crate) version: String,
    pub(crate) components: Vec<Component>,
    pub(crate) issued_at: Timestamp,
}

impl Versioned for ComponentsPayload {
    const TYP: &'static str = "components";

    fn version(&self) -> u32 {
        self.v
    }

    fn typ(&self) -> &str {
        &self.typ
    }
}

/// One download. At least one digest is present; the strongest one is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Component {
    pub(crate) id: String,
    /// `linux-image`; lists may name other kinds, which this build ignores.
    pub(crate) kind: String,
    pub(crate) version: String,
    pub(crate) url: String,
    pub(crate) size: u64,
    /// Lowercase hex digests of the download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sha512: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sha256: Option<String>,
    /// The digest of the Linux image's expanded disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) raw_sha512: Option<String>,
    #[serde(flatten)]
    pub(crate) extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ManifestError {
    #[error("the component list names no {0}")]
    Missing(&'static str),
    #[error("the component list's {id} is unusable: {reason}")]
    Unusable { id: String, reason: String },
}

/// The Linux image of `version`, which `address` says where a file of its release lies.
pub(crate) fn linux(
    components: &[Component],
    version: &str,
    address: impl Fn(&str) -> Option<Url>,
) -> Result<PinnedImage, ManifestError> {
    let component = components
        .iter()
        .find(|component| component.kind == LINUX)
        .ok_or(ManifestError::Missing("Linux image"))?;
    let unusable = |reason: String| ManifestError::Unusable {
        id: component.id.clone(),
        reason,
    };
    if component.version != version {
        return Err(unusable(format!(
            "version {:?}, not the pinned {version:?}",
            component.version
        )));
    }
    let url = Url::parse(&component.url).map_err(|_| unusable("bad URL".into()))?;
    let is_in_release = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .filter(|name| is_file_name(name))
        .and_then(&address)
        .is_some_and(|expected| expected == url && url.query().is_none());
    if !is_in_release {
        return Err(unusable("a URL outside its release".into()));
    }
    let digest = if let Some(hex) = &component.sha512 {
        ArchiveDigest::Sha512(
            hex.parse::<Sha512Digest>()
                .map_err(|_| unusable("bad SHA-512".into()))?,
        )
    } else if let Some(hex) = &component.sha256 {
        ArchiveDigest::Sha256(
            hex.parse::<Sha256Digest>()
                .map_err(|_| unusable("bad SHA-256".into()))?,
        )
    } else {
        return Err(unusable("no SHA-512 or SHA-256".into()));
    };
    let raw_sha512 = component
        .raw_sha512
        .as_deref()
        .map(str::parse::<Sha512Digest>)
        .transpose()
        .map_err(|_| unusable("bad raw SHA-512".into()))?;
    Ok(PinnedImage {
        version: component.version.clone(),
        url,
        digest,
        size: component.size,
        raw_sha512,
    })
}

fn is_file_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "20261021-2638";
    const FOLDER: &str =
        "https://github.com/owner/repo/releases/download/linux-image-20261021-2638/";

    fn address(name: &str) -> Option<Url> {
        Url::parse(FOLDER).unwrap().join(name).ok()
    }

    fn component(kind: &str) -> Component {
        Component {
            id: kind.to_owned(),
            kind: kind.to_owned(),
            version: VERSION.into(),
            url: format!("{FOLDER}debian-13-genericcloud-arm64-{VERSION}.tar.xz"),
            size: 10,
            sha512: Some("ab".repeat(64)),
            sha256: None,
            raw_sha512: None,
            extra: BTreeMap::default(),
        }
    }

    /// A list as the release pipeline writes it; kinds this build does not install are passed
    /// over.
    #[test]
    fn reads_a_published_list() {
        let payload: ComponentsPayload = serde_json::from_str(&format!(
            r#"{{"v": 1, "typ": "components", "platform": "macos-arm64", "version": "{VERSION}",
  "issuedAt": "2026-11-28T00:00:00Z",
  "components": [
  {{"id": "linux-base", "kind": "linux-image", "version": "{VERSION}",
   "url": "{FOLDER}debian-13-genericcloud-arm64-{VERSION}.tar.xz",
   "size": 214468324,
   "sha512": "33ffc4f1d6b685b33344043356fcc6b796c49162605ad9b00ef3881c6b92c572b1c066dec9c300457d463f4e92764aa81ab1fcaa22194f8aa3c8fa17323049dc",
   "rawSha512": "8a342bc89d56b52ddcbf40b4f231356cc292b60b9f9210913d4f91df3975ded24d86dc12a5dcd31d72b4be23e07ee34a555dd924a19343f3a6aafa5c849858eb",
   "archive": "tar.xz", "release": "trixie", "imageName": "debian-13-genericcloud-arm64"}},
  {{"id": "future-part", "kind": "future-part", "version": "1", "url": "https://example.invalid/part.zip",
   "size": 1, "sha1": "6ae73f4de6452dc57e62ec02b68eed92a4c21661", "archive": "zip"}}
]}}"#
        ))
        .unwrap();
        let image = linux(&payload.components, VERSION, address).unwrap();
        assert_eq!(image.version, VERSION);
        assert_eq!(image.size, 214_468_324);
        assert!(matches!(image.digest, ArchiveDigest::Sha512(_)));
        assert!(image.raw_sha512.is_some());
    }

    #[test]
    fn the_linux_image_uses_the_strongest_digest() {
        let mut linux_image = component(LINUX);
        linux_image.sha256 = Some("cd".repeat(32));
        linux_image.raw_sha512 = Some("ef".repeat(64));
        let pinned = linux(std::slice::from_ref(&linux_image), VERSION, address).unwrap();
        assert!(matches!(pinned.digest, ArchiveDigest::Sha512(_)));
        assert!(pinned.raw_sha512.is_some());
        linux_image.sha512 = None;
        assert!(matches!(
            linux(std::slice::from_ref(&linux_image), VERSION, address)
                .unwrap()
                .digest,
            ArchiveDigest::Sha256(_)
        ));
        linux_image.sha256 = None;
        linux_image
            .extra
            .insert("sha1".into(), serde_json::json!("00".repeat(20)));
        assert!(matches!(
            linux(std::slice::from_ref(&linux_image), VERSION, address),
            Err(ManifestError::Unusable { .. })
        ));
        assert_eq!(
            linux(&[], VERSION, address),
            Err(ManifestError::Missing("Linux image"))
        );
    }

    #[test]
    fn only_the_pinned_version_from_its_own_release() {
        let check = |change: &dyn Fn(&mut Component)| {
            let mut linux_image = component(LINUX);
            change(&mut linux_image);
            linux(&[linux_image], VERSION, address)
        };
        assert!(check(&|_| {}).is_ok());
        for change in [
            &|image: &mut Component| image.version = "20261101-1".into(),
            &|image: &mut Component| {
                image.url = "https://cloud.debian.org/images/cloud/trixie/x.tar.xz".into();
            },
            &|image: &mut Component| {
                image.url = "https://github.com/owner/repo/releases/download/linux-image-20261101-1/x.tar.xz".into();
            },
            &|image: &mut Component| {
                image.url = "https://github.com/other/repo/releases/download/linux-image-20261021-2638/x.tar.xz".into();
            },
            &|image: &mut Component| image.url = format!("{FOLDER}x.tar.xz?token=1"),
            &|image: &mut Component| image.url = format!("{FOLDER}..%2Fx.tar.xz"),
            &|image: &mut Component| image.url = format!("{FOLDER}.x"),
            &|image: &mut Component| {
                image.url = format!("http{}", &FOLDER[5..]) + "x.tar.xz";
            },
        ] as [&dyn Fn(&mut Component); 8]
        {
            assert!(
                matches!(check(change), Err(ManifestError::Unusable { .. })),
                "{:?}",
                check(change)
            );
        }
    }
}
