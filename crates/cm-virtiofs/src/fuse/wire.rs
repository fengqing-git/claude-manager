//! Encoding replies in the layouts of `fuse.h`.

use crate::tree::{Attr, DirItem, DirSink, Entry, FsStats};

use super::abi::CACHE_SECONDS;

pub(super) const ATTR_BYTES: usize = 88;
pub(super) const ENTRY_OUT_BYTES: usize = 40 + ATTR_BYTES;
const DIRENT_HEADER_BYTES: usize = 24;

/// A growing little-endian buffer.
#[derive(Default)]
pub(super) struct Writer(pub(super) Vec<u8>);

impl Writer {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }

    pub(super) fn u16(mut self, value: u16) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(super) fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(super) fn u64(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(super) fn zeros(mut self, count: usize) -> Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }

    fn attr(self, attr: &Attr) -> Self {
        self.u64(attr.ino)
            .u64(attr.size)
            .u64(attr.blocks)
            .u64(attr.atime)
            .u64(attr.mtime)
            .u64(attr.ctime)
            .u32(attr.atime_nanos)
            .u32(attr.mtime_nanos)
            .u32(attr.ctime_nanos)
            .u32(attr.mode)
            .u32(attr.nlink)
            .u32(attr.uid)
            .u32(attr.gid)
            .u32(0) // rdev: the guest must not get to reach its own devices through a Mac file
            .u32(attr.block_size)
            .u32(0) // flags
    }

    fn entry(self, entry: &Entry) -> Self {
        self.u64(entry.node)
            .u64(0) // generation: node ids are never reused
            .u64(CACHE_SECONDS)
            .u64(CACHE_SECONDS)
            .u32(0)
            .u32(0)
            .attr(&entry.attr)
    }
}

pub(super) fn entry_out(entry: &Entry) -> Vec<u8> {
    Writer::with_capacity(ENTRY_OUT_BYTES).entry(entry).0
}

pub(super) fn attr_out(attr: &Attr) -> Vec<u8> {
    Writer::with_capacity(16 + ATTR_BYTES)
        .u64(CACHE_SECONDS)
        .u32(0)
        .u32(0)
        .attr(attr)
        .0
}

pub(super) fn open_out(fh: u64) -> Vec<u8> {
    Writer::with_capacity(16).u64(fh).u32(0).u32(0).0
}

pub(super) fn statfs_out(stats: &FsStats) -> Vec<u8> {
    Writer::with_capacity(80)
        .u64(stats.blocks)
        .u64(stats.blocks_free)
        .u64(stats.blocks_available)
        .u64(stats.files)
        .u64(stats.files_free)
        .u32(stats.block_size)
        .u32(stats.name_length)
        .u32(stats.block_size) // frsize
        .zeros(4 + 6 * 4) // padding, spare
        .0
}

pub(super) fn size_out(size: u32) -> Vec<u8> {
    Writer::with_capacity(8).u32(size).u32(0).0
}

pub(super) fn offset_out(offset: u64) -> Vec<u8> {
    Writer::with_capacity(8).u64(offset).0
}

fn pad_to_eight(bytes: usize) -> usize {
    bytes.next_multiple_of(8)
}

/// A READDIR or READDIRPLUS reply being filled, up to `capacity` bytes.
pub(super) struct DirReply {
    bytes: Vec<u8>,
    capacity: usize,
    is_plus: bool,
}

impl DirReply {
    pub(super) fn new(capacity: usize, is_plus: bool) -> Self {
        Self {
            bytes: Vec::new(),
            capacity,
            is_plus,
        }
    }

    fn record_bytes(&self, name_len: usize) -> usize {
        let header = if self.is_plus { ENTRY_OUT_BYTES } else { 0 } + DIRENT_HEADER_BYTES;
        pad_to_eight(header + name_len)
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl DirSink for DirReply {
    fn fits(&self, name_len: usize) -> bool {
        self.bytes.len() + self.record_bytes(name_len) <= self.capacity
    }

    fn push(&mut self, item: DirItem<'_>) {
        let end = self.bytes.len() + self.record_bytes(item.name.len());
        let mut record = Writer(std::mem::take(&mut self.bytes));
        if self.is_plus {
            record = match &item.entry {
                Some(entry) => record.entry(entry),
                None => record.zeros(ENTRY_OUT_BYTES),
            };
        }
        record = record.u64(item.ino).u64(item.next_offset);
        record = record.u32(item.name.len() as u32).u32(item.kind);
        record.0.extend_from_slice(item.name);
        record.0.resize(end, 0);
        self.bytes = record.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr() -> Attr {
        Attr {
            ino: 7,
            size: 1,
            blocks: 2,
            atime: 3,
            mtime: 4,
            ctime: 5,
            atime_nanos: 6,
            mtime_nanos: 7,
            ctime_nanos: 8,
            mode: 9,
            nlink: 10,
            uid: 11,
            gid: 12,
            block_size: 13,
        }
    }

    #[test]
    fn reply_structs_have_the_sizes_in_fuse_h() {
        assert_eq!(
            entry_out(&Entry {
                node: 2,
                attr: attr()
            })
            .len(),
            128
        );
        assert_eq!(attr_out(&attr()).len(), 104);
        assert_eq!(open_out(1).len(), 16);
        assert_eq!(statfs_out(&FsStats::default()).len(), 80);
        assert_eq!(size_out(1).len(), 8);
        assert_eq!(offset_out(1).len(), 8);
    }

    #[test]
    fn dirents_are_padded_to_eight_bytes() {
        let mut reply = DirReply::new(1024, false);
        reply.push(DirItem {
            name: b"abc",
            ino: 1,
            kind: 8,
            next_offset: 1,
            entry: None,
        });
        assert_eq!(reply.into_bytes().len(), 32);
        let mut reply = DirReply::new(1024, true);
        reply.push(DirItem {
            name: b"12345678",
            ino: 1,
            kind: 8,
            next_offset: 1,
            entry: None,
        });
        assert_eq!(reply.into_bytes().len(), 128 + 24 + 8);
    }

    #[test]
    fn a_record_that_does_not_fit_is_refused_before_it_is_built() {
        let reply = DirReply::new(32, false);
        assert!(reply.fits(8));
        assert!(!reply.fits(9));
    }
}
