//! Files for the tests.
#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use super::create_sparse_disk;
use super::positional::write_all_at;

pub(super) const SPARSE_LENGTH: u64 = 96 << 20;
/// Where [`sparse_file`] has its second piece of data.
pub(super) const SECOND_DATA: u64 = 64 << 20;

/// A little data before and behind a large hole, and another hole at the end. APFS keeps no
/// holes of less than 16 MiB.
pub(super) fn sparse_file(folder: &Path) -> PathBuf {
    let path = folder.join("sparse.img");
    let file = create_sparse_disk(&path, SPARSE_LENGTH).unwrap();
    write_all_at(&file, b"first", 0).unwrap();
    write_all_at(&file, b"second", SECOND_DATA).unwrap();
    file.sync_all().unwrap();
    path
}

/// A file full of bytes that are not zero.
pub(super) fn dense_file(folder: &Path, length: usize) -> File {
    let path = folder.join(format!("dense-{length}.img"));
    std::fs::write(&path, dense_bytes(length)).unwrap();
    File::open(path).unwrap()
}

pub(super) fn dense_bytes(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index % 251) as u8 + 1).collect()
}

/// A [`Step`](super::Step) that never stops.
pub(super) fn go_on(_: u64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}
