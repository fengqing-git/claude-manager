//! Signed host assets copied through the read-only NoCloud seed, never downloaded by root scripts.
use super::SeedError;
use sha2::{Digest, Sha256};

const MACHINE_X86_64: u16 = 62;
const MACHINE_AARCH64: u16 = 183;

#[derive(Debug, Clone)]
pub struct GuestBridge {
    pub helper: Vec<u8>,
    pub helper_sha256: [u8; 32],
    pub packages: Vec<GuestPackage>,
    /// Bridges earlier official releases shipped, as signed with this one. Only a seed that
    /// holds one of them may keep booting it when writing the update fails (Windows).
    pub previous_helpers: Vec<[u8; 32]>,
}
#[derive(Debug, Clone)]
pub struct GuestPackage {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sha256: [u8; 32],
}
impl GuestBridge {
    pub(crate) fn validate(&self) -> Result<(), SeedError> {
        if self.helper.len() > 16 << 20
            || self.helper.len() < 64
            || &self.helper[..4] != b"\x7fELF"
            || self.helper[4] != 2
            || self.helper[5] != 1
            || <[u8; 32]>::from(Sha256::digest(&self.helper)) != self.helper_sha256
        {
            return Err(SeedError::Invalid(
                "guest bridge must be the pinned Linux ELF".into(),
            ));
        }
        // Windows mounts shares over sshfs, which needs packages; virtio-fs on macOS does not.
        let needs_packages = match u16::from_le_bytes([self.helper[18], self.helper[19]]) {
            MACHINE_X86_64 => true,
            MACHINE_AARCH64 => false,
            _ => {
                return Err(SeedError::Invalid(
                    "guest bridge is built for an unknown machine".into(),
                ));
            }
        };
        if self.previous_helpers.len() > 64 {
            return Err(SeedError::Invalid(
                "too many earlier guest bridges are listed".into(),
            ));
        }
        if (needs_packages && self.packages.is_empty()) || self.packages.len() > 64 {
            return Err(SeedError::Invalid(
                "guest bridge needs its pinned offline Debian dependencies".into(),
            ));
        }
        let mut total = self.helper.len();
        let mut names = std::collections::BTreeSet::new();
        for package in &self.packages {
            if !valid_package_name(&package.name, cfg!(windows))
                || !names.insert(package.name.to_ascii_lowercase())
                || !package.bytes.starts_with(b"!<arch>\n")
                || <[u8; 32]>::from(Sha256::digest(&package.bytes)) != package.sha256
            {
                return Err(SeedError::Invalid(
                    "invalid pinned Debian dependency".into(),
                ));
            }
            total = total
                .checked_add(package.bytes.len())
                .ok_or_else(|| SeedError::Invalid("guest dependencies exceed seed limit".into()))?;
        }
        if total > 96 << 20 {
            return Err(SeedError::Invalid(
                "guest dependencies exceed seed limit".into(),
            ));
        }
        Ok(())
    }
    pub(super) fn checksum_file(&self) -> String {
        let mut value = format!("{}  /run/cm-seed/cm-bridge\n", hex(&self.helper_sha256));
        for package in &self.packages {
            value.push_str(&format!(
                "{}  /run/cm-seed/{}\n",
                hex(&package.sha256),
                package.name
            ));
        }
        value
    }
}
fn valid_package_name(name: &str, windows: bool) -> bool {
    name.ends_with(".deb")
        && name.len() <= 120
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b".-_+".contains(&byte) || (windows && byte == b'~')
        })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge() -> GuestBridge {
        let mut helper = vec![0; 64];
        helper[..6].copy_from_slice(b"\x7fELF\x02\x01");
        helper[18..20].copy_from_slice(&62u16.to_le_bytes());
        GuestBridge {
            helper_sha256: Sha256::digest(&helper).into(),
            helper,
            packages: (0..57)
                .map(|index| {
                    let bytes = b"!<arch>\n".to_vec();
                    GuestPackage {
                        name: format!("dependency-{index}.deb"),
                        sha256: Sha256::digest(&bytes).into(),
                        bytes,
                    }
                })
                .collect(),
            previous_helpers: Vec::new(),
        }
    }

    #[test]
    fn accepts_the_complete_pinned_dependency_closure() {
        let bridge = bridge();
        assert!(bridge.validate().is_ok());
        assert_eq!(bridge.checksum_file().lines().count(), 58);
    }

    #[test]
    fn windows_accepts_pinned_debian_versions_with_tildes() {
        for name in [
            "init-system-helpers_1.69~deb13u1_all.deb",
            "libglib2.0-0t64_2.84.4-3~deb13u5_amd64.deb",
            "openssl-provider-legacy_3.5.7-1~deb13u2_amd64.deb",
        ] {
            assert!(valid_package_name(name, true), "{name}");
            assert!(!valid_package_name(name, false), "{name}");
        }
        for windows in [false, true] {
            assert!(valid_package_name("libacl1_2.3.2-2+b1_amd64.deb", windows));
        }
    }

    #[test]
    fn package_names_reject_paths_and_unsafe_characters_on_every_platform() {
        for name in [
            "../dependency.deb",
            r"..\dependency.deb",
            "C:dependency.deb",
            "dependency\n.deb",
            "dependency\r.deb",
            "dependency\t.deb",
            "dependency\0.deb",
            "dependency\u{7f}.deb",
            "dependency'.deb",
            "dependency\".deb",
            "dependency name.deb",
            "dependency.deb ",
            "dependency.deb.exe",
        ] {
            for windows in [false, true] {
                assert!(!valid_package_name(name, windows), "{name:?}");
            }
        }
        let too_long = format!("{}.deb", "a".repeat(117));
        for windows in [false, true] {
            assert!(!valid_package_name(&too_long, windows));
        }
    }

    #[test]
    fn rejects_modified_assets_and_non_basename_packages() {
        let mut changed = bridge();
        changed.helper[32] = 1;
        assert!(changed.validate().is_err());
        let mut changed = bridge();
        changed.packages[0].bytes.push(1);
        assert!(changed.validate().is_err());
        let mut changed = bridge();
        changed.packages[0].name = "../dependency.deb".into();
        assert!(changed.validate().is_err());
        let mut changed = bridge();
        changed.previous_helpers = vec![[0; 32]; 65];
        assert!(changed.validate().is_err());
    }
}
