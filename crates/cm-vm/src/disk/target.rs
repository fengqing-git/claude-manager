//! The file a copy goes to: written from front to back, with holes where nothing is written.

use std::fs::File;
use std::io;
use std::ops::Range;

use super::positional::write_all_at;

/// On Windows a copy goes through the system's cache, which would take in gigabytes and write
/// them all at the end, when no progress shows and nothing can stop it.
const FLUSH_EVERY: u64 = 64 << 20;

pub(super) struct SparseTarget<'a> {
    file: &'a File,
    /// Where the last run ended.
    end: u64,
    /// Written since the last flush.
    unflushed: u64,
}

impl<'a> SparseTarget<'a> {
    /// `file` must be empty: what is never written has to read as zeros.
    pub(super) fn new(file: &'a File, length: u64) -> io::Result<Self> {
        if file.metadata()?.len() != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the file to copy to is not empty",
            ));
        }
        #[cfg(windows)]
        crate::qemu::windows::mark_sparse(file)?;
        file.set_len(length)?;
        Ok(Self {
            file,
            end: 0,
            unflushed: 0,
        })
    }

    /// Writes whole blocks at `offset`, behind everything that was written before.
    pub(super) fn write(&mut self, offset: u64, run: &[u8]) -> io::Result<()> {
        write_all_at(self.file, run, offset)?;
        if self.end < offset {
            keep_hole(self.file, self.end..offset);
        }
        self.end = offset + run.len() as u64;
        self.unflushed += run.len() as u64;
        if cfg!(windows) && self.unflushed >= FLUSH_EVERY {
            self.file.sync_data()?;
            self.unflushed = 0;
        }
        Ok(())
    }

    /// Waits until all of it is on the disk.
    pub(super) fn finish(self) -> io::Result<()> {
        self.file.sync_all()
    }
}

/// APFS fills gaps of less than 16 MiB between what is written with zeros that take room, which
/// can double a disk that Linux wrote here and there. They are freed again at once.
#[cfg(target_os = "macos")]
fn keep_hole(file: &File, gap: Range<u64>) {
    // Without it the copy is only larger.
    let _ = super::macos::punch_hole(file, gap);
}

/// NTFS leaves a gap alone.
#[cfg(not(target_os = "macos"))]
fn keep_hole(_file: &File, _gap: Range<u64>) {}
