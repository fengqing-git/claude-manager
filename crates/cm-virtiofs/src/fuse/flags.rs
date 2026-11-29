//! Linux flag values that mean something else, or nothing, on macOS.

use nix::errno::Errno;
use nix::fcntl::OFlag;
use nix::unistd::Whence;

use crate::tree::RenameMode;

/// aarch64 Linux, from `asm-generic/fcntl.h` (`arch/arm64` only changes O_DIRECTORY and friends).
mod linux {
    pub(super) const O_ACCMODE: u32 = 0o3;
    pub(super) const O_WRONLY: u32 = 0o1;
    pub(super) const O_RDWR: u32 = 0o2;
    pub(super) const O_CREAT: u32 = 0o100;
    pub(super) const O_EXCL: u32 = 0o200;
    pub(super) const O_TRUNC: u32 = 0o1000;
    pub(super) const O_APPEND: u32 = 0o2000;

    pub(super) const RENAME_NOREPLACE: u32 = 1;
    pub(super) const RENAME_EXCHANGE: u32 = 2;

    pub(super) const XATTR_CREATE: u32 = 1;
    pub(super) const XATTR_REPLACE: u32 = 2;

    pub(super) const SEEK_SET: u32 = 0;
    pub(super) const SEEK_END: u32 = 2;
    pub(super) const SEEK_DATA: u32 = 3;
    pub(super) const SEEK_HOLE: u32 = 4;
}

/// Keeps only the access mode, append, truncate and create flags. Everything else the guest set
/// (O_DIRECT, O_DSYNC, O_NOATIME…) is its own kernel's business.
pub(super) fn open_flags(guest: u32) -> Result<OFlag, Errno> {
    let mut flags = match guest & linux::O_ACCMODE {
        0 => OFlag::O_RDONLY,
        linux::O_WRONLY => OFlag::O_WRONLY,
        linux::O_RDWR => OFlag::O_RDWR,
        _ => return Err(Errno::EINVAL),
    };
    for (bit, flag) in [
        (linux::O_CREAT, OFlag::O_CREAT),
        (linux::O_EXCL, OFlag::O_EXCL),
        (linux::O_TRUNC, OFlag::O_TRUNC),
        (linux::O_APPEND, OFlag::O_APPEND),
    ] {
        if guest & bit != 0 {
            flags |= flag;
        }
    }
    Ok(flags)
}

pub(super) fn rename_mode(guest: u32) -> Result<RenameMode, Errno> {
    match guest {
        0 => Ok(RenameMode::Replace),
        linux::RENAME_NOREPLACE => Ok(RenameMode::NoReplace),
        linux::RENAME_EXCHANGE => Ok(RenameMode::Exchange),
        _ => Err(Errno::EINVAL),
    }
}

pub(super) fn xattr_flags(guest: u32) -> Result<i32, Errno> {
    match guest {
        0 => Ok(0),
        linux::XATTR_CREATE => Ok(libc::XATTR_CREATE),
        linux::XATTR_REPLACE => Ok(libc::XATTR_REPLACE),
        _ => Err(Errno::EINVAL),
    }
}

/// SEEK_DATA and SEEK_HOLE are swapped between Linux and macOS. SEEK_CUR is refused, because the
/// handle's position is not meaningful: reads and writes all say their own offset.
pub(super) fn whence(guest: u32) -> Result<Whence, Errno> {
    match guest {
        linux::SEEK_SET => Ok(Whence::SeekSet),
        linux::SEEK_END => Ok(Whence::SeekEnd),
        linux::SEEK_DATA => Ok(Whence::SeekData),
        linux::SEEK_HOLE => Ok(Whence::SeekHole),
        _ => Err(Errno::EINVAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_flags_are_translated_from_linux_numbers() {
        assert_eq!(open_flags(0), Ok(OFlag::O_RDONLY));
        assert_eq!(open_flags(0o1), Ok(OFlag::O_WRONLY));
        assert_eq!(open_flags(0o2), Ok(OFlag::O_RDWR));
        assert_eq!(open_flags(0o101), Ok(OFlag::O_WRONLY | OFlag::O_CREAT));
        assert_eq!(open_flags(0o201), Ok(OFlag::O_WRONLY | OFlag::O_EXCL));
        assert_eq!(open_flags(0o1001), Ok(OFlag::O_WRONLY | OFlag::O_TRUNC));
        assert_eq!(open_flags(0o2001), Ok(OFlag::O_WRONLY | OFlag::O_APPEND));
    }

    #[test]
    fn other_linux_open_flags_are_dropped() {
        // O_NONBLOCK, O_DSYNC, O_DIRECTORY, O_NOFOLLOW, O_DIRECT, O_LARGEFILE, O_NOATIME, O_CLOEXEC.
        for flag in [
            0o4000, 0o10000, 0o40000, 0o100000, 0o200000, 0o400000, 0o1000000, 0o2000000,
        ] {
            assert_eq!(open_flags(flag), Ok(OFlag::O_RDONLY), "{flag:o}");
        }
    }

    #[test]
    fn an_impossible_access_mode_is_refused() {
        assert_eq!(open_flags(0o3), Err(Errno::EINVAL));
    }

    #[test]
    fn rename_flags_map_to_modes() {
        assert_eq!(rename_mode(0), Ok(RenameMode::Replace));
        assert_eq!(rename_mode(1), Ok(RenameMode::NoReplace));
        assert_eq!(rename_mode(2), Ok(RenameMode::Exchange));
        assert_eq!(rename_mode(3), Err(Errno::EINVAL));
        assert_eq!(rename_mode(4), Err(Errno::EINVAL));
    }

    #[test]
    fn seek_data_and_hole_are_the_other_way_round_on_macos() {
        assert_eq!(libc::SEEK_HOLE, 3);
        assert_eq!(libc::SEEK_DATA, 4);
        assert!(matches!(whence(3), Ok(Whence::SeekData)));
        assert!(matches!(whence(4), Ok(Whence::SeekHole)));
        assert_eq!(whence(1).err(), Some(Errno::EINVAL));
        assert_eq!(whence(5).err(), Some(Errno::EINVAL));
    }

    #[test]
    fn xattr_flags_are_translated() {
        assert_eq!(xattr_flags(1), Ok(libc::XATTR_CREATE));
        assert_eq!(xattr_flags(2), Ok(libc::XATTR_REPLACE));
        assert_eq!(xattr_flags(3), Err(Errno::EINVAL));
    }
}
