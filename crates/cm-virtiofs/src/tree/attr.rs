//! What the guest sees of a host file: its attributes, with the owner and inode number rewritten.

use nix::sys::stat::FileStat;

use super::Owner;

const FORMAT_MASK: u32 = libc::S_IFMT as u32;
/// The inode number's bits that carry the device tag. They stay below 2^53 so that tools reading
/// `st_ino` as a double (Node.js) still tell files apart.
const DEVICE_TAG_SHIFT: u32 = 44;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Directory,
    Regular,
    Symlink,
    /// FIFOs, sockets and devices: never opened, because opening one has side effects.
    Special,
}

impl Kind {
    pub(super) fn of(stat: &FileStat) -> Self {
        let format = u32::from(stat.st_mode) & FORMAT_MASK;
        if format == u32::from(libc::S_IFDIR) {
            Self::Directory
        } else if format == u32::from(libc::S_IFREG) {
            Self::Regular
        } else if format == u32::from(libc::S_IFLNK) {
            Self::Symlink
        } else {
            Self::Special
        }
    }
}

/// The same fields as `fuse_attr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attr {
    pub(crate) ino: u64,
    pub(crate) size: u64,
    pub(crate) blocks: u64,
    pub(crate) atime: u64,
    pub(crate) mtime: u64,
    pub(crate) ctime: u64,
    pub(crate) atime_nanos: u32,
    pub(crate) mtime_nanos: u32,
    pub(crate) ctime_nanos: u32,
    pub(crate) mode: u32,
    pub(crate) nlink: u32,
    pub(crate) uid: u32,
    pub(crate) gid: u32,
    pub(crate) block_size: u32,
}

/// The owner a node appears to have after any in-memory chown.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct OwnerOverride {
    pub(super) uid: Option<u32>,
    pub(super) gid: Option<u32>,
}

impl Attr {
    pub(super) fn from_stat(stat: &FileStat, owner: Owner, chown: OwnerOverride) -> Self {
        // Setuid and setgid are never reported: the host owner they refer to is not the one
        // shown, and a chown inside the guest could otherwise make them meaningful.
        let suid_bits = u32::from(libc::S_ISUID | libc::S_ISGID);
        Self {
            ino: reported_ino(device(stat), stat.st_ino),
            size: stat.st_size as u64,
            blocks: stat.st_blocks as u64,
            atime: stat.st_atime as u64,
            mtime: stat.st_mtime as u64,
            ctime: stat.st_ctime as u64,
            atime_nanos: stat.st_atime_nsec as u32,
            mtime_nanos: stat.st_mtime_nsec as u32,
            ctime_nanos: stat.st_ctime_nsec as u32,
            mode: u32::from(stat.st_mode) & !suid_bits,
            nlink: u32::from(stat.st_nlink),
            uid: chown.uid.unwrap_or(owner.uid),
            gid: chown.gid.unwrap_or(owner.gid),
            block_size: stat.st_blksize as u32,
        }
    }
}

pub(super) fn device(stat: &FileStat) -> u64 {
    u64::from(stat.st_dev as u32)
}

/// Stable within a device across restarts, so a git index stays valid after a reboot. XOR keeps
/// it one-to-one within a device; two devices stay distinct unless their tags collide.
pub(super) fn reported_ino(device: u64, ino: u64) -> u64 {
    let tag = device.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56;
    (ino ^ (tag << DEVICE_TAG_SHIFT)).max(2)
}

/// Keeps only the rwx bits, plus sticky on directories.
pub(super) fn settable_mode(mode: u32, is_directory: bool) -> u32 {
    let keep = if is_directory { 0o1777 } else { 0o777 };
    mode & keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_ino_is_stable_and_separates_devices() {
        assert_eq!(reported_ino(0x100_0012, 42), reported_ino(0x100_0012, 42));
        assert_ne!(reported_ino(0x100_0012, 42), reported_ino(0x100_0012, 43));
        assert_ne!(reported_ino(0x100_0012, 42), reported_ino(0x100_0013, 42));
        assert!(reported_ino(0x100_0012, 42) < (1 << 53));
    }

    #[test]
    fn settable_mode_drops_setuid_and_setgid() {
        assert_eq!(settable_mode(0o6755, false), 0o755);
        assert_eq!(settable_mode(0o7755, true), 0o1755);
        assert_eq!(settable_mode(0o1644, false), 0o644);
    }
}
