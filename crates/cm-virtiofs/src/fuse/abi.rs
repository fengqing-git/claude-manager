//! The Linux FUSE wire format, from `include/uapi/linux/fuse.h` at v6.12 (protocol 7.41).

pub(super) const MAJOR: u32 = 7;
pub(super) const MINOR: u32 = 41;
/// QEMU's EDK2 firmware speaks 7.31, and nothing older has to be supported.
pub(super) const MIN_MINOR: u32 = 31;

pub(super) const IN_HEADER_BYTES: usize = 40;
pub(super) const OUT_HEADER_BYTES: usize = 16;

pub(super) const MAX_WRITE_BYTES: usize = 1 << 20;
pub(super) const MAX_READ_BYTES: usize = 1 << 20;
pub(super) const MAX_READAHEAD_BYTES: u32 = 1 << 20;
pub(super) const MAX_PAGES: u16 = 256;
pub(super) const WRITE_IN_BYTES: usize = 40;
/// The largest request: a full-size WRITE. Anything else that long is a BATCH_FORGET.
pub(super) const MAX_REQUEST_BYTES: usize = IN_HEADER_BYTES + WRITE_IN_BYTES + MAX_WRITE_BYTES;

/// How long the guest may trust an entry or its attributes, in seconds.
pub(super) const CACHE_SECONDS: u64 = 1;

pub(super) mod opcode {
    pub(in crate::fuse) const LOOKUP: u32 = 1;
    pub(in crate::fuse) const FORGET: u32 = 2;
    pub(in crate::fuse) const GETATTR: u32 = 3;
    pub(in crate::fuse) const SETATTR: u32 = 4;
    pub(in crate::fuse) const READLINK: u32 = 5;
    pub(in crate::fuse) const SYMLINK: u32 = 6;
    pub(in crate::fuse) const MKNOD: u32 = 8;
    pub(in crate::fuse) const MKDIR: u32 = 9;
    pub(in crate::fuse) const UNLINK: u32 = 10;
    pub(in crate::fuse) const RMDIR: u32 = 11;
    pub(in crate::fuse) const RENAME: u32 = 12;
    pub(in crate::fuse) const LINK: u32 = 13;
    pub(in crate::fuse) const OPEN: u32 = 14;
    pub(in crate::fuse) const READ: u32 = 15;
    pub(in crate::fuse) const WRITE: u32 = 16;
    pub(in crate::fuse) const STATFS: u32 = 17;
    pub(in crate::fuse) const RELEASE: u32 = 18;
    pub(in crate::fuse) const FSYNC: u32 = 20;
    pub(in crate::fuse) const SETXATTR: u32 = 21;
    pub(in crate::fuse) const GETXATTR: u32 = 22;
    pub(in crate::fuse) const LISTXATTR: u32 = 23;
    pub(in crate::fuse) const REMOVEXATTR: u32 = 24;
    pub(in crate::fuse) const FLUSH: u32 = 25;
    pub(in crate::fuse) const INIT: u32 = 26;
    pub(in crate::fuse) const OPENDIR: u32 = 27;
    pub(in crate::fuse) const READDIR: u32 = 28;
    pub(in crate::fuse) const RELEASEDIR: u32 = 29;
    pub(in crate::fuse) const FSYNCDIR: u32 = 30;
    pub(in crate::fuse) const ACCESS: u32 = 34;
    pub(in crate::fuse) const CREATE: u32 = 35;
    pub(in crate::fuse) const INTERRUPT: u32 = 36;
    pub(in crate::fuse) const DESTROY: u32 = 38;
    pub(in crate::fuse) const BATCH_FORGET: u32 = 42;
    pub(in crate::fuse) const FALLOCATE: u32 = 43;
    pub(in crate::fuse) const READDIRPLUS: u32 = 44;
    pub(in crate::fuse) const RENAME2: u32 = 45;
    pub(in crate::fuse) const LSEEK: u32 = 46;
}

/// INIT flags (`FUSE_*`).
pub(super) mod init {
    pub(in crate::fuse) const ASYNC_READ: u32 = 1 << 0;
    /// Without this the kernel splits writes into single pages.
    pub(in crate::fuse) const BIG_WRITES: u32 = 1 << 5;
    pub(in crate::fuse) const AUTO_INVAL_DATA: u32 = 1 << 12;
    pub(in crate::fuse) const DO_READDIRPLUS: u32 = 1 << 13;
    pub(in crate::fuse) const READDIRPLUS_AUTO: u32 = 1 << 14;
    pub(in crate::fuse) const PARALLEL_DIROPS: u32 = 1 << 18;
    /// Without this the kernel ignores `max_pages`, which caps I/O at 128 KiB.
    pub(in crate::fuse) const MAX_PAGES: u32 = 1 << 22;
    pub(in crate::fuse) const CACHE_SYMLINKS: u32 = 1 << 23;
}

/// `fuse_setattr_in.valid` bits (`FATTR_*`).
pub(super) mod set_attr {
    pub(in crate::fuse) const MODE: u32 = 1 << 0;
    pub(in crate::fuse) const UID: u32 = 1 << 1;
    pub(in crate::fuse) const GID: u32 = 1 << 2;
    pub(in crate::fuse) const SIZE: u32 = 1 << 3;
    pub(in crate::fuse) const ATIME: u32 = 1 << 4;
    pub(in crate::fuse) const MTIME: u32 = 1 << 5;
    pub(in crate::fuse) const FH: u32 = 1 << 6;
    pub(in crate::fuse) const ATIME_NOW: u32 = 1 << 7;
    pub(in crate::fuse) const MTIME_NOW: u32 = 1 << 8;
}

pub(super) const GETATTR_FH: u32 = 1 << 0;

/// `fuse_in_header`.
#[derive(Clone, Copy, Debug)]
pub(super) struct InHeader {
    pub(super) len: u32,
    pub(super) opcode: u32,
    pub(super) unique: u64,
    pub(super) node: u64,
    pub(super) total_extlen: u16,
}

impl InHeader {
    pub(super) fn parse(bytes: &[u8; IN_HEADER_BYTES]) -> Self {
        let u32_at = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let u64_at = |at: usize| u64::from(u32_at(at)) | (u64::from(u32_at(at + 4)) << 32);
        Self {
            len: u32_at(0),
            opcode: u32_at(4),
            unique: u64_at(8),
            node: u64_at(16),
            total_extlen: u16::from_le_bytes([bytes[36], bytes[37]]),
        }
    }
}
