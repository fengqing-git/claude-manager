use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use cm_model::HardwareProfile;
use sha2::{Digest, Sha256};

/// Everything a backend needs to run one instance's VM.
#[derive(Debug, Clone)]
pub struct VmSpec {
    pub id: String,
    pub cpus: u32,
    pub memory_mib: u64,
    pub root_disk: PathBuf,
    pub seed_disk: PathBuf,
    pub nics: Vec<NicSpec>,
    pub shares: ShareSet,
    /// Per-instance directory for firmware variables, locks and logs.
    pub state_dir: PathBuf,
    /// Who shared files belong to inside Linux, whatever they are on the host.
    pub guest_owner: GuestOwner,
    /// The machine the guest is told it runs on. `None` leaves QEMU's own defaults.
    pub hardware: Option<HardwareProfile>,
    /// Host folders the guest must never see, even inside a shared folder: Claude Manager's
    /// own. Fixed for the VM's life.
    pub hidden: Vec<PathBuf>,
    /// The account whose id the seed's `meta-data` names when it is not `id`: a copy keeps its
    /// source's, so cloud-init does not provision it again. Windows checks the seed against it.
    pub seed_identity: Option<uuid::Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestOwner {
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NicSpec {
    pub mac: MacAddress,
    pub mtu: u16,
}

impl NicSpec {
    pub const DEFAULT_MTU: u16 = 1500;
}

/// What a backend can do; callers adapt instead of probing for errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HypervisorCaps {
    pub runtime_share_updates: bool,
    pub seed_format: SeedFormat,
    pub max_mtu: u16,
    pub memory_return: MemoryReturn,
    /// The smallest free block worth handing back, as Linux's `page_reporting_order`: 4 KiB
    /// doubled this many times.
    pub reporting_order: u32,
}

/// When Linux hands the memory it frees back to the host (virtio-balloon free page reporting).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemoryReturn {
    /// Whenever Linux frees it, because reusing returned memory is cheap: HVF faults it back
    /// in by itself, and on WHPX the bundled QEMU refills it 2 MiB at a time (Windows QEMU
    /// patch 0002) where Windows offers partial unmap and `WHvAdviseGpaRange`.
    #[default]
    Always,
    /// Only while the account is quiet (cm-instance's `memory_trim`), where WHPX lacks what
    /// that refill needs, as on Windows 10: the hypervisor faults returned memory back in one
    /// page at a time (about 19 s per GiB per vCPU on the test PC), so reporting stays off while
    /// anyone works.
    WhileIdle,
}

/// How cloud-init configuration reaches the guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedFormat {
    /// NoCloud data on a read-only FAT disk labelled `CIDATA`.
    NoCloudFat,
}

/// Host folders exposed to the guest, keyed by a short stable name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShareSet(pub BTreeMap<ShareKey, SharedDir>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedDir {
    pub host_path: PathBuf,
    pub read_only: bool,
    /// Set for an account's conversation view (`docs/conversation-sync.md`): `host_path` holds
    /// the account's own projects, and the projects of its shared folders come from the library.
    pub conversations: Option<ConversationView>,
}

impl SharedDir {
    /// An ordinary shared folder.
    pub fn folder(host_path: PathBuf, read_only: bool) -> Self {
        Self {
            host_path,
            read_only,
            conversations: None,
        }
    }
}

/// What an account's conversation view takes from this computer's conversation library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationView {
    /// This computer's Claude Code `projects` folder, canonical.
    pub library: PathBuf,
    /// The shared folders the account may use.
    pub rules: cm_conversations::Rules,
    /// Where each conversation the account starts in the library is recorded, one
    /// [`cm_conversations::Origin`] line each.
    pub origin_log: PathBuf,
    /// The account recorded in `origin_log`.
    pub account: String,
}

/// Name of one shared folder inside the guest's share root: `[a-z0-9-]{1,32}`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShareKey(String);

#[derive(Debug, thiserror::Error)]
#[error("share key {0:?} must be 1-32 characters of a-z, 0-9 or '-'")]
pub struct InvalidShareKey(pub String);

impl ShareKey {
    pub const MAX_LEN: usize = 32;

    pub fn new(key: impl Into<String>) -> Result<Self, InvalidShareKey> {
        let key = key.into();
        let is_valid = (1..=Self::MAX_LEN).contains(&key.len())
            && key
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if is_valid {
            Ok(Self(key))
        } else {
            Err(InvalidShareKey(key))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ShareKey {
    type Err = InvalidShareKey;

    fn from_str(key: &str) -> Result<Self, Self::Err> {
        Self::new(key)
    }
}

impl fmt::Display for ShareKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A unicast, locally administered Ethernet address.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MacAddress([u8; 6]);

impl MacAddress {
    /// Stable per instance, so the guest's network config keeps matching across boots.
    pub fn for_instance(instance_id: &str) -> Self {
        let digest = Sha256::digest(instance_id.as_bytes());
        let mut octets = [0u8; 6];
        octets.copy_from_slice(&digest[..6]);
        octets[0] = (octets[0] & 0b1111_1100) | 0b0000_0010;
        Self(octets)
    }

    /// Parses `aa:bb:cc:dd:ee:ff`. Only unicast addresses are accepted.
    pub fn parse(text: &str) -> Option<Self> {
        let mut octets = [0u8; 6];
        let mut parts = text.split(':');
        for octet in &mut octets {
            *octet = u8::from_str_radix(parts.next()?, 16).ok()?;
        }
        if parts.next().is_some() || octets[0] & 0b1 != 0 {
            return None;
        }
        Some(Self(octets))
    }

    pub fn octets(&self) -> [u8; 6] {
        self.0
    }
}

impl fmt::Display for MacAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, f] = self.0;
        write!(formatter, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}")
    }
}

impl fmt::Debug for MacAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_simple_share_keys() {
        for key in ["a", "project-1", "0", &"x".repeat(32)] {
            assert!(ShareKey::new(key).is_ok(), "{key}");
        }
    }

    #[test]
    fn rejects_share_keys_outside_the_alphabet() {
        for key in ["", "A", "a_b", "a/b", "..", "é", &"x".repeat(33)] {
            assert!(ShareKey::new(key).is_err(), "{key}");
        }
    }

    #[test]
    fn instance_mac_is_stable_unicast_and_locally_administered() {
        let mac = MacAddress::for_instance("3f2a");
        assert_eq!(mac, MacAddress::for_instance("3f2a"));
        assert_ne!(mac, MacAddress::for_instance("3f2b"));
        assert_eq!(mac.octets()[0] & 0b11, 0b10);
        assert_eq!(mac.to_string().len(), 17);
    }
}
