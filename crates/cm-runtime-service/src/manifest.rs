use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;

pub const PUBLIC_KEY: &[u8; 32] = include_bytes!("../../../scripts/windows/release-public-key.bin");
pub const MAX_MANIFEST: usize = 4 * 1024 * 1024;
/// The account browser's program and its file list, as the signed inventory names them.
pub const BROWSER_PROGRAM: &str = "browser/chrome.exe";
pub const BROWSER_MANIFEST: &str = "browser/cm-browser-manifest.json";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: u32,
    pub platform: String,
    pub build_id: String,
    pub data_directory: String,
    pub files: Vec<Member>,
    #[serde(default)]
    pub linux: Option<LinuxAssets>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub path: PathBuf,
    pub role: Role,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Service,
    Client,
    Library,
    LinuxQemu,
    LinuxFirmware,
    Browser,
    Data,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinuxAssets {
    pub qemu: PathBuf,
    pub firmware_code: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid signed runtime release")]
    Invalid,
    #[error("invalid runtime release signature")]
    Signature,
}

pub fn verify(bytes: &[u8], signature: &[u8]) -> Result<Release, Error> {
    verify_with_key(bytes, signature, PUBLIC_KEY)
}

fn verify_with_key(bytes: &[u8], signature: &[u8], key: &[u8; 32]) -> Result<Release, Error> {
    if bytes.is_empty() || bytes.len() > MAX_MANIFEST || signature.len() != 64 {
        return Err(Error::Invalid);
    }
    VerifyingKey::from_bytes(key)
        .map_err(|_| Error::Signature)?
        .verify_strict(
            bytes,
            &Signature::from_slice(signature).map_err(|_| Error::Signature)?,
        )
        .map_err(|_| Error::Signature)?;
    let release: Release = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
    release.validate()?;
    Ok(release)
}

impl Release {
    fn validate(&self) -> Result<(), Error> {
        if self.version != 1
            || self.platform != "windows-x86_64"
            || self.build_id.is_empty()
            || self.build_id.len() > 80
            || self.data_directory != "dev.zoe.claude-manager"
            || self.files.is_empty()
            || self.files.len() > 200_000
        {
            return Err(Error::Invalid);
        }
        let mut names = HashSet::new();
        let mut size = 0u64;
        for member in &self.files {
            if !safe_path(&member.path)
                || !names.insert(member.path.to_string_lossy().to_ascii_lowercase())
                || member.sha256.len() != 64
                || !member
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(Error::Invalid);
            }
            size = size.checked_add(member.size).ok_or(Error::Invalid)?;
            if size > 128 * 1024 * 1024 * 1024 {
                return Err(Error::Invalid);
            }
        }
        if self
            .files
            .iter()
            .filter(|m| m.role == Role::Service)
            .count()
            != 1
        {
            return Err(Error::Invalid);
        }
        if let Some(linux) = &self.linux
            && (!self
                .files
                .iter()
                .any(|m| m.path == linux.qemu && m.role == Role::LinuxQemu)
                || !self
                    .files
                    .iter()
                    .any(|m| m.path == linux.firmware_code && m.role == Role::LinuxFirmware))
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}

pub fn safe_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().count() <= 64
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && path.to_str().is_some_and(|value| {
            !value.contains(['\\', ':', '\0']) && !value.chars().any(char::is_control)
        })
        && path.iter().all(|part| {
            part.to_str().is_some_and(|v| {
                v.is_ascii()
                    && !v.ends_with(['.', ' '])
                    && !matches!(
                        v.split('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_uppercase()
                            .as_str(),
                        "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
                    )
                    && !["COM", "LPT"].iter().any(|prefix| {
                        let base = v.split('.').next().unwrap_or("").to_ascii_uppercase();
                        base.strip_prefix(prefix).is_some_and(|suffix| {
                            matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
                        })
                    })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_verified_before_untrusted_json() {
        assert!(matches!(verify(b"{}", &[0; 64]), Err(Error::Signature)));
    }

    #[test]
    fn accepts_only_exact_bytes_signed_by_the_selected_key() {
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&[7; 32]);
        let bytes = serde_json::to_vec(&serde_json::json!({"version":1,"platform":"windows-x86_64","build_id":"test-1","data_directory":"dev.zoe.claude-manager","files":[{"path":"service.exe","role":"service","size":3,"sha256":"0".repeat(64)}]})).expect("manifest");
        let signature = key.sign(&bytes).to_bytes();
        assert!(verify_with_key(&bytes, &signature, key.verifying_key().as_bytes()).is_ok());
        let mut modified = bytes;
        modified.push(b' ');
        assert!(verify_with_key(&modified, &signature, key.verifying_key().as_bytes()).is_err());
    }

    #[test]
    fn release_paths_cannot_escape_or_address_streams() {
        for path in ["../outside", "/absolute", "a:b", r"a\b", "nul.txt", "name."] {
            assert!(!safe_path(Path::new(path)), "{path}");
        }
        assert!(safe_path(Path::new("linux/qemu/cm-sandbox.exe")));
    }

    #[test]
    fn still_rejects_unknown_keys_and_roles() {
        let base = serde_json::json!({
            "version": 1,
            "platform": "windows-x86_64",
            "build_id": "test-1",
            "data_directory": "dev.zoe.claude-manager",
            "files": [{"path": "service.exe", "role": "service", "size": 3, "sha256": "0".repeat(64)}],
        });
        let mut unknown_key = base.clone();
        unknown_key["camera"] = serde_json::json!({});
        assert!(serde_json::from_value::<Release>(unknown_key).is_err());
        let mut unknown_role = base;
        unknown_role["files"][0]["role"] = serde_json::json!("phone");
        assert!(serde_json::from_value::<Release>(unknown_role).is_err());
    }
}
