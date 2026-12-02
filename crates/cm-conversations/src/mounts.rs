//! The mounted file systems, as the kernel last knew them: asking never waits on one of them.

#![allow(unsafe_code)]

use std::ffi::{CStr, OsStr};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use nix::libc;

/// Mounted between counting and listing.
const SPARE: usize = 16;
const MAX_MOUNTS: usize = 4096;

pub(crate) struct Mount {
    pub(crate) path: PathBuf,
    /// On one of this computer's disks, rather than another computer's or mounted on demand.
    pub(crate) is_local: bool,
}

/// `None` when the kernel does not say.
pub(crate) fn mounted() -> Option<Vec<Mount>> {
    // SAFETY: without a buffer the call only counts.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let room = usize::try_from(count).ok().filter(|count| *count > 0)? + SPARE;
    if room > MAX_MOUNTS {
        return None;
    }
    let mut records: Vec<MaybeUninit<libc::statfs>> = Vec::with_capacity(room);
    records.resize_with(room, MaybeUninit::zeroed);
    let bytes = i32::try_from(room * size_of::<libc::statfs>()).ok()?;
    // SAFETY: `records` is writable for `bytes` bytes.
    let filled = unsafe { libc::getfsstat(records.as_mut_ptr().cast(), bytes, libc::MNT_NOWAIT) };
    let filled = usize::try_from(filled).ok().filter(|filled| *filled > 0)?;
    if filled >= room {
        // More than there was room for: some may be missing.
        return None;
    }
    Some(
        records[..filled]
            .iter()
            .map(|record| {
                // SAFETY: the kernel filled this record in, and it started zeroed.
                mount(unsafe { record.assume_init_ref() })
            })
            .collect(),
    )
}

fn mount(record: &libc::statfs) -> Mount {
    // SAFETY: the kernel ends the name within its buffer.
    let path = unsafe { CStr::from_ptr(record.f_mntonname.as_ptr()) };
    let flag = |flag: libc::c_int| record.f_flags & flag.unsigned_abs() != 0;
    Mount {
        path: PathBuf::from(OsStr::from_bytes(path.to_bytes())),
        is_local: flag(libc::MNT_LOCAL) && !flag(libc::MNT_AUTOMOUNTED),
    }
}
