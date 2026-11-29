use super::super::Result;
use super::super::protocol::ensure;
use super::assets;
use serde::Deserialize;
use std::path::Path;

pub(super) const MAX_SOURCE: usize = 32768;
pub(super) const FILE: &str = "fingerprint-canvas-transfer.js";
const PREFIX: &str = "async function canvasTransferSample(options = {}) {";

pub(super) struct TransferAssets {
    pub(super) sample: String,
    pub(super) sha256: String,
}

#[derive(Deserialize)]
struct Descriptor {
    #[serde(default)]
    canvas_transfers: bool,
    canvas_transfer_profile_version: Option<u32>,
    canvas_transfer_source_sha256: Option<String>,
    #[serde(default)]
    canvas_transfer_source_bytes: usize,
}

pub(super) fn load(root: &Path, manifest: &[u8]) -> Result<Option<TransferAssets>> {
    let descriptor: Descriptor = serde_json::from_slice(manifest)?;
    let source = assets::read(root, FILE, MAX_SOURCE)?;
    if !descriptor.canvas_transfers {
        ensure(
            source.is_none()
                && descriptor.canvas_transfer_profile_version.is_none()
                && descriptor.canvas_transfer_source_sha256.is_none()
                && descriptor.canvas_transfer_source_bytes == 0,
            "unrequested Canvas transfer source or claim is refused",
        )?;
        return Ok(None);
    }
    ensure(
        descriptor.canvas_transfer_profile_version == Some(1),
        "Canvas transfer profile v1 is required",
    )?;
    let bytes = source.ok_or("selected Canvas transfer source is missing")?;
    let sha256 = assets::sha256(&bytes);
    ensure(
        descriptor.canvas_transfer_source_sha256.as_deref() == Some(sha256.as_str())
            && descriptor.canvas_transfer_source_bytes == bytes.len(),
        "Canvas transfer source differs from its private manifest",
    )?;
    let sample = String::from_utf8(bytes)?;
    ensure(
        sample.starts_with(PREFIX) && !sample.contains('\0'),
        "a standalone bounded Canvas transfer source is required",
    )?;
    Ok(Some(TransferAssets { sample, sha256 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    #[test]
    fn only_explicit_hash_bound_private_transfer_sources_are_accepted() {
        let root = tempfile::tempdir().unwrap();
        assert!(load(root.path(), b"{}").unwrap().is_none());
        let source = format!("{PREFIX}return {{}};}}").into_bytes();
        let path = root.path().join(FILE);
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap()
            .write_all(&source)
            .unwrap();
        let value = json!({"canvas_transfers":true,"canvas_transfer_profile_version":1,
            "canvas_transfer_source_sha256":assets::sha256(&source),"canvas_transfer_source_bytes":source.len()});
        assert!(
            load(root.path(), &serde_json::to_vec(&value).unwrap())
                .unwrap()
                .is_some()
        );
        assert!(load(root.path(), b"{}").is_err());
        for (key, replacement) in [
            ("canvas_transfer_profile_version", json!(2)),
            ("canvas_transfer_source_bytes", json!(1)),
            ("canvas_transfer_source_sha256", json!("bad")),
        ] {
            let mut invalid = value.clone();
            invalid[key] = replacement;
            assert!(load(root.path(), &serde_json::to_vec(&invalid).unwrap()).is_err());
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(load(root.path(), &serde_json::to_vec(&value).unwrap()).is_err());
    }

    #[test]
    fn duplicate_fields_and_non_boolean_selection_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        assert!(
            load(
                root.path(),
                br#"{"canvas_transfers":false,"canvas_transfers":true}"#
            )
            .is_err()
        );
        assert!(load(root.path(), br#"{"canvas_transfers":1}"#).is_err());
        assert_eq!(MAX_SOURCE, 32768);
        assert_eq!(super::super::assets::MAX_SOURCE, 65536);
    }
}
