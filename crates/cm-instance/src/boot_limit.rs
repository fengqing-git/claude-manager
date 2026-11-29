//! How long a boot may take before it fails.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

const FIRST_BOOT_LIMIT: Duration = Duration::from_secs(180);
const BOOT_LIMIT: Duration = Duration::from_secs(60);
/// The firmware's rewrite of its variable store took 151 s under WHPX.
const TIDYING_LIMIT: Duration = Duration::from_secs(300);
/// OVMF rewrites the store during a boot that leaves less than its largest variable size
/// (33,792 B) free. The margin covers one boot's writes with QEMU's stock firmware (about 5 KB).
const LOW_STORE_FREE: u64 = 48 * 1024;
const MAX_STORE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BootLimit {
    pub(crate) duration: Duration,
    /// The firmware is likely to rewrite its variable store before Linux starts.
    pub(crate) is_tidying_firmware: bool,
}

pub(crate) fn boot_limit(
    is_first_boot_done: bool,
    store_free: Option<u64>,
    is_windows: bool,
) -> BootLimit {
    let (duration, is_tidying_firmware) = if !is_first_boot_done {
        (FIRST_BOOT_LIMIT, false)
    } else if is_windows && store_free.is_some_and(|free| free < LOW_STORE_FREE) {
        (TIDYING_LIMIT, true)
    } else {
        (BOOT_LIMIT, false)
    };
    BootLimit {
        duration,
        is_tidying_firmware,
    }
}

/// Blocks. Free bytes in the firmware's variable store; `None` when it cannot tell.
pub(crate) fn store_free(path: &Path) -> Option<u64> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_STORE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).ok()?);
    std::fs::File::open(path)
        .ok()?
        .take(MAX_STORE_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    cm_vm::uefi_variables::variable_store_free(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(duration: u64, is_tidying_firmware: bool) -> BootLimit {
        BootLimit {
            duration: Duration::from_secs(duration),
            is_tidying_firmware,
        }
    }

    #[test]
    fn the_first_boot_keeps_its_own_limit() {
        assert_eq!(boot_limit(false, None, false), limit(180, false));
        assert_eq!(boot_limit(false, Some(0), true), limit(180, false));
    }

    #[test]
    fn later_boots_get_a_minute() {
        assert_eq!(boot_limit(true, Some(200_000), true), limit(60, false));
        assert_eq!(boot_limit(true, Some(200_000), false), limit(60, false));
    }

    #[test]
    fn a_nearly_full_store_on_windows_waits_for_the_firmware() {
        assert_eq!(boot_limit(true, Some(35_092), true), limit(300, true));
        assert_eq!(boot_limit(true, Some(49_151), true), limit(300, true));
        assert_eq!(boot_limit(true, Some(0), true), limit(300, true));
        assert_eq!(boot_limit(true, Some(49_152), true), limit(60, false));
    }

    #[test]
    fn other_hosts_and_unknown_stores_keep_a_minute() {
        assert_eq!(boot_limit(true, Some(35_092), false), limit(60, false));
        assert_eq!(boot_limit(true, None, true), limit(60, false));
    }

    /// A volume holding an empty store with the plain variable header.
    fn empty_store(store_size: u32) -> Vec<u8> {
        let header_length = 0x48;
        let volume_length = header_length + store_size as usize;
        let mut bytes = vec![0xff; volume_length];
        bytes[..header_length].fill(0);
        bytes[0x20..0x28].copy_from_slice(&(volume_length as u64).to_le_bytes());
        bytes[0x28..0x2c].copy_from_slice(b"_FVH");
        bytes[0x30..0x32].copy_from_slice(&(header_length as u16).to_le_bytes());
        let store = &mut bytes[header_length..header_length + 28];
        store[..16].copy_from_slice(&[
            0x16, 0x36, 0xcf, 0xdd, 0x75, 0x32, 0x64, 0x41, 0x98, 0xb6, 0xfe, 0x85, 0x70, 0x7f,
            0xfe, 0x7d,
        ]);
        store[16..20].copy_from_slice(&store_size.to_le_bytes());
        store[20..28].copy_from_slice(&[0x5a, 0xfe, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn reads_the_store_from_its_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("uefi-vars.fd");
        std::fs::write(&path, empty_store(1024)).unwrap();
        assert_eq!(store_free(&path), Some(1024 - 28));
    }

    #[test]
    fn a_missing_or_unusual_file_is_unknown() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(store_free(&directory.path().join("missing.fd")), None);
        assert_eq!(store_free(directory.path()), None);

        let oversized = directory.path().join("oversized.fd");
        let file = std::fs::File::create(&oversized).unwrap();
        file.set_len(MAX_STORE_BYTES + 1).unwrap();
        assert_eq!(store_free(&oversized), None);
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_a_symbolic_link() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("real.fd");
        std::fs::write(&target, empty_store(1024)).unwrap();
        let link = directory.path().join("uefi-vars.fd");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(store_free(&link), None);
    }
}
