use super::super::Result;
use super::super::protocol::ensure;
use super::media_assets::{self, MediaAssets};
use super::transfer_assets::{self, TransferAssets};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub(super) const MAX_SOURCE: usize = 65536;
const MAX_FONT: usize = 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Modes {
    pub(super) fonts: bool,
    pub(super) speech: bool,
    pub(super) media: bool,
}

pub(super) struct Assets {
    pub(super) sample: String,
    pub(super) sample_sha256: String,
    pub(super) modes: Modes,
    pub(super) font: Option<Vec<u8>>,
    pub(super) media: Option<MediaAssets>,
    pub(super) transfer: Option<TransferAssets>,
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn private_metadata(value: &fs::Metadata, bound: usize, uid: u32) -> bool {
    value.is_file()
        && value.nlink() == 1
        && value.mode() & 0o7777 == 0o600
        && value.uid() == uid
        && value.len() > 0
        && value.len() <= bound as u64
}

pub(super) fn read(root: &Path, name: &str, bound: usize) -> Result<Option<Vec<u8>>> {
    let path = root.join(name);
    ensure(
        path.parent() == Some(root),
        "fingerprint assets must be direct output children",
    )?;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let before = file.metadata()?;
    ensure(
        private_metadata(&before, bound, nix::unistd::geteuid().as_raw()),
        "fingerprint assets must be private owned bounded regular files",
    )?;
    let mut data = Vec::new();
    (&file).take(bound as u64 + 1).read_to_end(&mut data)?;
    let after = file.metadata()?;
    let stamp = |value: &fs::Metadata| {
        (
            value.dev(),
            value.ino(),
            value.size(),
            value.mode(),
            value.uid(),
            value.nlink(),
            value.mtime(),
            value.mtime_nsec(),
            value.ctime(),
            value.ctime_nsec(),
        )
    };
    ensure(
        data.len() <= bound && data.len() as u64 == before.len() && stamp(&before) == stamp(&after),
        "fingerprint asset changed while being read",
    )?;
    Ok(Some(data))
}

pub(super) fn load(root: &Path) -> Result<Option<Assets>> {
    let directory = fs::symlink_metadata(root)?;
    ensure(
        root.canonicalize()? == root
            && directory.is_dir()
            && directory.mode() & 0o077 == 0
            && directory.uid() == nix::unistd::geteuid().as_raw(),
        "private fingerprint output required",
    )?;
    let Some(bytes) = read(root, "fingerprint-sample.js", MAX_SOURCE)? else {
        ensure(
            read(root, "fingerprint-manifest.json", MAX_SOURCE)?.is_none()
                && read(
                    root,
                    "fingerprint-media-sample.js",
                    super::media_assets::MAX_MEDIA_SOURCE,
                )?
                .is_none()
                && read(root, transfer_assets::FILE, transfer_assets::MAX_SOURCE)?.is_none(),
            "selected fingerprint assets cannot omit the baseline source",
        )?;
        return Ok(None);
    };
    let manifest_bytes = read(root, "fingerprint-manifest.json", MAX_SOURCE)?
        .ok_or("fingerprint manifest is missing")?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    let sample_sha256 = sha256(&bytes);
    ensure(
        manifest["version"].as_u64() == Some(1)
            && manifest["sample_source_sha256"] == sample_sha256,
        "private fingerprint sample differs from its manifest",
    )?;
    let modes: Modes = serde_json::from_value(manifest["modes"].clone())?;
    let media = media_assets::load(root, &manifest_bytes, modes)?;
    let transfer = transfer_assets::load(root, &manifest_bytes)?;
    let sample = String::from_utf8(bytes)?;
    ensure(
        sample.starts_with("async function sample(overrides = {}) {") && !sample.contains('\0'),
        "expected a standalone bounded fingerprint sample",
    )?;
    let font = read(root, "fingerprint-font.woff", MAX_FONT)?;
    if let Some(bytes) = &font {
        ensure(
            bytes.len() >= 44
                && (bytes.starts_with(b"wOFF") || bytes.starts_with(b"wOF2"))
                && manifest["font_fixture_sha256"] == sha256(bytes)
                && manifest["font_fixture_bytes"].as_u64() == Some(bytes.len() as u64),
            "private WOFF fixture differs from its manifest",
        )?;
    } else {
        ensure(
            manifest["font_fixture_sha256"].is_null(),
            "the selected font fixture is missing",
        )?;
    }
    Ok(Some(Assets {
        sample,
        sample_sha256,
        modes,
        font,
        media,
        transfer,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn private_directory() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        directory
    }

    fn private_file(root: &Path, name: &str, bytes: &[u8]) {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(root.join(name))
            .unwrap();
        file.write_all(bytes).unwrap();
    }

    #[test]
    fn missing_sample_keeps_legacy_acceptance_unchanged() {
        let output = private_directory();
        assert!(
            load(&output.path().canonicalize().unwrap())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn asset_metadata_refuses_an_unowned_file_without_changing_ownership() {
        let output = private_directory();
        private_file(output.path(), "asset", b"fixture");
        let metadata = fs::metadata(output.path().join("asset")).unwrap();
        assert!(private_metadata(&metadata, 64, metadata.uid()));
        assert!(!private_metadata(
            &metadata,
            64,
            metadata.uid().wrapping_add(1)
        ));
    }

    #[test]
    fn refuses_symlink_hardlink_public_or_oversized_assets() {
        let output = private_directory();
        private_file(output.path(), "owned", b"fixture");
        symlink(output.path().join("owned"), output.path().join("linked")).unwrap();
        assert!(read(output.path(), "linked", 64).is_err());
        fs::hard_link(output.path().join("owned"), output.path().join("hard")).unwrap();
        assert!(read(output.path(), "owned", 64).is_err());
        private_file(output.path(), "public", b"fixture");
        fs::set_permissions(
            output.path().join("public"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert!(read(output.path(), "public", 64).is_err());
        private_file(output.path(), "large", &[0; 65]);
        assert!(read(output.path(), "large", 64).is_err());
    }

    #[test]
    fn refuses_manifest_hash_mismatch_and_non_boolean_modes() {
        let output = private_directory();
        private_file(
            output.path(),
            "fingerprint-sample.js",
            b"async function sample(overrides = {}) {}",
        );
        private_file(
            output.path(),
            "fingerprint-manifest.json",
            br#"{"version":1,"sample_source_sha256":"wrong"}"#,
        );
        assert!(load(&output.path().canonicalize().unwrap()).is_err());
        assert!(
            serde_json::from_str::<Modes>(r#"{"fonts":1,"speech":false,"media":false}"#).is_err()
        );
    }
}
