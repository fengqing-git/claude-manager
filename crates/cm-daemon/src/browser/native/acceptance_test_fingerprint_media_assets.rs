use super::super::Result;
use super::super::protocol::ensure;
use super::assets::{self, Modes};
use serde::Deserialize;
use std::path::Path;

pub(super) const MAX_MEDIA_SOURCE: usize = 32768;
const FILE: &str = "fingerprint-media-sample.js";
const PREFIX: &str = "async function mediaSample(options = {}) {";

pub(super) struct MediaAssets {
    pub(super) sample: String,
    pub(super) sha256: String,
}

#[derive(Deserialize)]
struct Descriptor {
    #[serde(default)]
    virtual_media: bool,
    media_profile_version: Option<u32>,
    media_source_sha256: Option<String>,
    #[serde(default)]
    media_source_bytes: usize,
}

pub(super) fn load(root: &Path, manifest: &[u8], modes: Modes) -> Result<Option<MediaAssets>> {
    let descriptor: Descriptor = serde_json::from_slice(manifest)?;
    let source = assets::read(root, FILE, MAX_MEDIA_SOURCE)?;
    if !descriptor.virtual_media {
        ensure(
            source.is_none()
                && descriptor.media_profile_version.is_none()
                && descriptor.media_source_sha256.is_none()
                && descriptor.media_source_bytes == 0,
            "unrequested virtual media source or version is refused",
        )?;
        return Ok(None);
    }
    ensure(
        modes.media && descriptor.media_profile_version == Some(1),
        "virtual media v1 requires explicit media mode",
    )?;
    let bytes = source.ok_or("selected virtual media source is missing")?;
    let sha256 = assets::sha256(&bytes);
    ensure(
        descriptor.media_source_sha256.as_deref() == Some(sha256.as_str())
            && descriptor.media_source_bytes == bytes.len(),
        "private virtual media source differs from its manifest",
    )?;
    let sample = String::from_utf8(bytes)?;
    ensure(
        sample.starts_with(PREFIX) && !sample.contains('\0'),
        "expected a standalone bounded media source",
    )?;
    Ok(Some(MediaAssets { sample, sha256 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};

    fn modes(media: bool) -> Modes {
        Modes {
            fonts: false,
            speech: false,
            media,
        }
    }

    fn source(root: &Path) -> Vec<u8> {
        let bytes = format!("{PREFIX}return {{}};}}").into_bytes();
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(root.join(FILE))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
        bytes
    }

    fn descriptor(bytes: &[u8]) -> serde_json::Value {
        json!({"virtual_media":true,"media_profile_version":1,
            "media_source_sha256":assets::sha256(bytes),"media_source_bytes":bytes.len()})
    }

    #[test]
    fn legacy_manifest_has_no_media_acceptance_and_never_invents_a_source() {
        let root = tempfile::tempdir().unwrap();
        assert!(load(root.path(), b"{}", modes(false)).unwrap().is_none());
        source(root.path());
        assert!(load(root.path(), b"{}", modes(true)).is_err());
    }

    #[test]
    fn explicit_version_hash_length_and_mode_are_required() {
        let root = tempfile::tempdir().unwrap();
        let bytes = source(root.path());
        let manifest = descriptor(&bytes);
        assert!(
            load(
                root.path(),
                &serde_json::to_vec(&manifest).unwrap(),
                modes(true)
            )
            .unwrap()
            .is_some()
        );
        assert!(
            load(
                root.path(),
                &serde_json::to_vec(&manifest).unwrap(),
                modes(false)
            )
            .is_err()
        );
        for (key, value) in [
            ("media_profile_version", json!(2)),
            ("media_source_bytes", json!(1)),
            ("media_source_sha256", json!("wrong")),
        ] {
            let mut changed = manifest.clone();
            changed[key] = value;
            assert!(
                load(
                    root.path(),
                    &serde_json::to_vec(&changed).unwrap(),
                    modes(true)
                )
                .is_err()
            );
        }
        let absent = tempfile::tempdir().unwrap();
        assert!(
            load(
                absent.path(),
                &serde_json::to_vec(&manifest).unwrap(),
                modes(true)
            )
            .is_err()
        );
        assert!(
            load(
                root.path(),
                br#"{"virtual_media":false,"virtual_media":true}"#,
                modes(true)
            )
            .is_err()
        );
    }

    #[test]
    fn media_sidecars_refuse_links_public_permissions_and_excess_bytes() {
        let root = tempfile::tempdir().unwrap();
        let bytes = source(root.path());
        let manifest = serde_json::to_vec(&descriptor(&bytes)).unwrap();
        fs::set_permissions(root.path().join(FILE), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(root.path(), &manifest, modes(true)).is_err());
        fs::set_permissions(root.path().join(FILE), fs::Permissions::from_mode(0o600)).unwrap();
        fs::hard_link(root.path().join(FILE), root.path().join("other")).unwrap();
        assert!(load(root.path(), &manifest, modes(true)).is_err());
        let linked = tempfile::tempdir().unwrap();
        symlink(root.path().join(FILE), linked.path().join(FILE)).unwrap();
        assert!(load(linked.path(), &manifest, modes(true)).is_err());
        let large = tempfile::tempdir().unwrap();
        let payload = vec![b'a'; MAX_MEDIA_SOURCE + 1];
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(large.path().join(FILE))
            .unwrap()
            .write_all(&payload)
            .unwrap();
        assert!(
            load(
                large.path(),
                &serde_json::to_vec(&descriptor(&payload)).unwrap(),
                modes(true)
            )
            .is_err()
        );
    }
}
