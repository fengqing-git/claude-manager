use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use serde::Deserialize;

const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Assets {
    pub(super) version: u32,
    pub(super) qemu: PathBuf,
    pub(super) firmware_code: PathBuf,
    pub(super) variables_template: PathBuf,
    pub(super) helper: PathBuf,
    pub(super) packages: Vec<PathBuf>,
    /// The Debian packages first-time setup installs (git, ncurses-term and what the base
    /// image lacks); older stages have none, and setup then downloads them.
    #[serde(default)]
    pub(super) setup_packages: Vec<PathBuf>,
    /// Claude Desktop's display program for Linux; older stages have none.
    #[serde(default)]
    pub(super) desktop_display: Option<PathBuf>,
    /// SHA-256 of the guest bridges earlier official releases shipped: a seed holding one may
    /// keep booting it when writing this release's bridge in fails. Older stages list none.
    #[serde(default)]
    previous_helpers: Vec<String>,
}

const MAX_PREVIOUS_HELPERS: usize = 64;

impl Assets {
    pub(super) fn validate(&self, qemu: &Path, firmware_code: &Path) -> io::Result<()> {
        if self.version != 1
            || self.qemu != qemu
            || self.firmware_code != firmware_code
            || self.packages.is_empty()
            || self.packages.len() > 64
            || self.setup_packages.len() > 64
            || self.previous_helpers().is_none()
        {
            return Err(context(
                "validate linux/assets.json against signed inventory",
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid Linux runtime configuration",
                ),
            ));
        }
        Ok(())
    }

    /// The earlier bridges' hashes; `None` for anything but at most 64 lowercase hex SHA-256s.
    pub(super) fn previous_helpers(&self) -> Option<Vec<[u8; 32]>> {
        if self.previous_helpers.len() > MAX_PREVIOUS_HELPERS {
            return None;
        }
        self.previous_helpers
            .iter()
            .map(|text| {
                if text.len() != 64
                    || !text
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return None;
                }
                let mut hash = [0; 32];
                for (index, byte) in hash.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
                }
                Some(hash)
            })
            .collect()
    }
}

pub(super) fn read(file: &mut (impl Read + Seek)) -> io::Result<Assets> {
    // Hash verification leaves this same pinned handle at EOF.
    file.rewind()
        .map_err(|error| context("rewind verified linux/assets.json", error))?;
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| context("read linux/assets.json", error))?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(context(
            "read linux/assets.json",
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Linux runtime configuration exceeds limit",
            ),
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| context("parse linux/assets.json", io::Error::other(error)))
}

#[derive(Debug, thiserror::Error)]
#[error("{stage}")]
struct StageError {
    stage: &'static str,
    #[source]
    source: io::Error,
}

pub(super) fn context(stage: &'static str, source: io::Error) -> io::Error {
    io::Error::new(source.kind(), StageError { stage, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_vm::qemu::PinnedFile;
    use sha2::{Digest, Sha256};
    use std::io::{Cursor, SeekFrom};

    const CONFIG: &[u8] = br#"{"version":1,"qemu":"linux/qemu.exe","firmware_code":"linux/code.fd","variables_template":"linux/vars.fd","helper":"linux/helper","packages":["linux/package.deb"]}"#;

    #[test]
    fn reads_the_same_verified_handle_after_hashing_to_eof() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("assets.json");
        std::fs::write(&path, CONFIG).unwrap();
        let pinned = PinnedFile {
            path,
            sha256: Sha256::digest(CONFIG).into(),
        };
        let mut verified = pinned.verify().unwrap();
        assert_eq!(verified.stream_position().unwrap(), CONFIG.len() as u64);
        let assets = read(&mut verified).unwrap();
        assets
            .validate(Path::new("linux/qemu.exe"), Path::new("linux/code.fd"))
            .unwrap();
        assert_eq!(assets.variables_template, Path::new("linux/vars.fd"));
        assert_eq!(assets.helper, Path::new("linux/helper"));
        assert_eq!(assets.packages, [PathBuf::from("linux/package.deb")]);
        assert!(assets.setup_packages.is_empty(), "older stages list none");
        assert_eq!(
            assets.previous_helpers(),
            Some(Vec::new()),
            "older stages list none"
        );
        assert_eq!(
            assets.desktop_display, None,
            "older stages ship no display program"
        );
        assert_eq!(verified.stream_position().unwrap(), CONFIG.len() as u64);
        drop(verified);
        std::fs::write(&pinned.path, b"{}").unwrap();
        assert!(pinned.verify().is_err());
    }

    #[test]
    fn rejects_invalid_or_oversized_configuration_with_its_stage() {
        for bytes in [
            Vec::new(),
            b"not JSON".to_vec(),
            vec![b' '; MAX_CONFIG_BYTES as usize + 1],
        ] {
            let error = read(&mut Cursor::new(bytes)).unwrap_err();
            let detail = crate::errors::Chain(&error).to_string();
            assert!(detail.contains("linux/assets.json"), "{detail}");
            assert!(
                detail.contains("parse ") || detail.contains("exceeds limit"),
                "{detail}"
            );
        }
    }

    #[test]
    fn rejects_configuration_that_disagrees_with_the_signed_inventory() {
        let mut assets = read(&mut Cursor::new(CONFIG)).unwrap();
        assert!(
            assets
                .validate(Path::new("other.exe"), &assets.firmware_code)
                .is_err()
        );
        assert!(
            assets
                .validate(&assets.qemu, Path::new("other.fd"))
                .is_err()
        );
        assets.version = 2;
        assert!(
            assets
                .validate(&assets.qemu, &assets.firmware_code)
                .is_err()
        );
        assets.version = 1;
        assets.packages.clear();
        assert!(
            assets
                .validate(&assets.qemu, &assets.firmware_code)
                .is_err()
        );
        assets.packages = vec![PathBuf::from("linux/package.deb"); 65];
        assert!(
            assets
                .validate(&assets.qemu, &assets.firmware_code)
                .is_err()
        );
    }

    #[test]
    fn reads_the_earlier_bridges_and_refuses_anything_else() {
        let earlier = "b87c38bb4192b79a1051b99995b73b2fe6aff3744d4d66725943e17c50a321c8";
        let config = |list: &str| {
            let text = std::str::from_utf8(CONFIG).unwrap();
            format!("{},\"previous_helpers\":{list}}}", &text[..text.len() - 1])
        };
        let assets = read(&mut Cursor::new(config(&format!("[\"{earlier}\"]")))).unwrap();
        assets
            .validate(&assets.qemu, &assets.firmware_code)
            .unwrap();
        let hashes = assets.previous_helpers().unwrap();
        assert_eq!(hashes.len(), 1);
        assert_eq!(hashes[0][..4], [0xb8, 0x7c, 0x38, 0xbb]);
        assert_eq!(hashes[0][31], 0xc8);
        let many = format!("[{}]", vec![format!("\"{earlier}\""); 65].join(","));
        for list in [
            format!("[\"{}\"]", earlier.to_uppercase()),
            format!("[\"{}\"]", &earlier[..62]),
            format!("[\"{earlier}00\"]"),
            format!("[\"{}zz\"]", &earlier[..62]),
            "[\"+87c38bb4192b79a1051b99995b73b2fe6aff3744d4d66725943e17c50a321c8\"]".to_owned(),
            many,
        ] {
            let assets = read(&mut Cursor::new(config(&list))).unwrap();
            assert!(
                assets
                    .validate(&assets.qemu, &assets.firmware_code)
                    .is_err(),
                "{list}"
            );
        }
    }

    #[test]
    fn preserves_the_stage_and_operating_system_error() {
        let source = io::Error::from_raw_os_error(13);
        let kind = source.kind();
        let error = context("verify installed control release", source);
        let detail = crate::errors::Chain(&error).to_string();
        assert_eq!(error.kind(), kind);
        assert!(
            detail.starts_with("verify installed control release: "),
            "{detail}"
        );
        assert!(detail.contains("os error 13"), "{detail}");
    }

    #[test]
    fn seek_failure_is_reported_without_reading_unverified_bytes() {
        struct CannotSeek;
        impl Read for CannotSeek {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("must not read when rewind failed");
            }
        }
        impl Seek for CannotSeek {
            fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
                Err(io::Error::from_raw_os_error(13))
            }
        }
        let error = read(&mut CannotSeek).unwrap_err();
        let detail = crate::errors::Chain(&error).to_string();
        assert!(
            detail.starts_with("rewind verified linux/assets.json: "),
            "{detail}"
        );
        assert!(detail.contains("os error 13"), "{detail}");
    }
}
