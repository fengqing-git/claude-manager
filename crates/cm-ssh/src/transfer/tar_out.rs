//! Writing a tar stream of local files in-process (on a blocking thread).

use std::io::{self, BufReader, Read, Write};
use std::sync::atomic::Ordering;

use tar::{EntryType, Header};

use crate::transfer::Progress;
use crate::transfer::safe_fs::{Entry, Kind, Tree};

const READ_BUFFER: usize = 256 * 1024;

/// Archives `entries` (paths relative to `tree`'s root) into `writer`. Files are opened
/// without following links; links and special files are left out.
pub(crate) fn write_tar(
    tree: &Tree,
    entries: &[Entry],
    writer: impl Write,
    progress: &Progress,
) -> io::Result<()> {
    let mut builder = tar::Builder::new(writer);
    builder.mode(tar::HeaderMode::Complete);
    for entry in entries {
        let mut header = Header::new_gnu();
        header.set_mode(entry.mode & 0o7777);
        header.set_mtime(u64::try_from(entry.mtime).unwrap_or(0));
        match entry.kind {
            Kind::Dir => {
                header.set_entry_type(EntryType::Directory);
                header.set_size(0);
                builder.append_data(&mut header, &entry.path, io::empty())?;
            }
            Kind::File => {
                let file = tree.open_read(&entry.path)?;
                header.set_entry_type(EntryType::Regular);
                header.set_size(entry.size);
                let reader = Exact {
                    inner: BufReader::with_capacity(READ_BUFFER, file).take(entry.size),
                    remaining: entry.size,
                    progress,
                };
                builder.append_data(&mut header, &entry.path, reader)?;
                progress.files.fetch_add(1, Ordering::Relaxed);
            }
            Kind::Symlink | Kind::Other => {
                tracing::debug!("leaving a link or special file out of the archive");
            }
        }
    }
    builder.into_inner()?.flush()
}

/// Exactly `remaining` bytes, or an error when the file shrank while archived (the header
/// already promised its size).
struct Exact<'a, R> {
    inner: R,
    remaining: u64,
    progress: &'a Progress,
}

impl<R: Read> Read for Exact<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let read = self.inner.read(buffer)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a file got shorter while it was sent",
            ));
        }
        self.remaining -= read as u64;
        self.progress
            .bytes
            .fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}
