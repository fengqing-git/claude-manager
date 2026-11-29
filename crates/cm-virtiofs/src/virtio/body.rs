//! The FUSE server's view of a chain: its readable and writable buffers as byte streams.

use std::io;
use std::os::fd::BorrowedFd;

use super::chain::Segments;
use super::guest_memory::{GuestMemory, GuestRange};
use crate::transport::{ReplyBody, RequestBody};

/// The readable side of a chain. Bytes are copied out once and the position only moves forward.
pub(crate) struct GuestRequestBody<'a> {
    memory: &'a GuestMemory,
    segments: Segments,
    position: usize,
}

impl<'a> GuestRequestBody<'a> {
    pub(crate) fn new(memory: &'a GuestMemory, segments: Segments) -> Self {
        Self {
            memory,
            segments,
            position: 0,
        }
    }
}

impl RequestBody for GuestRequestBody<'_> {
    fn remaining(&self) -> usize {
        self.segments.total_len() - self.position
    }

    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<()> {
        if out.len() > self.remaining() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut filled = 0;
        for range in self.segments.slice(self.position, out.len()) {
            let end = filled + range.len();
            self.memory
                .read_bytes(range, 0, &mut out[filled..end])
                .map_err(io::Error::other)?;
            filled = end;
        }
        self.position += filled;
        Ok(())
    }

    fn write_to_file(
        &mut self,
        file: BorrowedFd<'_>,
        offset: u64,
        len: usize,
    ) -> io::Result<usize> {
        let target = len.min(self.remaining());
        let written = transfer_all(target, offset, |done, file_offset| {
            let sources = self.segments.slice(self.position + done, target - done);
            self.memory.write_file_from(file, file_offset, &sources)
        })?;
        self.position += written;
        Ok(written)
    }
}

/// The writable side of a chain. Sequential writes append after the furthest byte written.
pub(crate) struct GuestReplyBody<'a> {
    memory: &'a GuestMemory,
    segments: Segments,
    written: usize,
}

impl<'a> GuestReplyBody<'a> {
    pub(crate) fn new(memory: &'a GuestMemory, segments: Segments) -> Self {
        Self {
            memory,
            segments,
            written: 0,
        }
    }

    fn store(&self, offset: usize, bytes: &[u8]) -> io::Result<()> {
        let mut copied = 0;
        for range in self.segments.slice(offset, bytes.len()) {
            let end = copied + range.len();
            self.memory
                .write_bytes(range, 0, &bytes[copied..end])
                .map_err(io::Error::other)?;
            copied = end;
        }
        Ok(())
    }

    fn check_fits(&self, offset: usize, len: usize) -> io::Result<usize> {
        offset
            .checked_add(len)
            .filter(|&end| end <= self.segments.total_len())
            .ok_or_else(|| io::ErrorKind::WriteZero.into())
    }
}

impl ReplyBody for GuestReplyBody<'_> {
    fn capacity(&self) -> usize {
        self.segments.total_len()
    }

    fn written(&self) -> usize {
        self.written
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let end = self.check_fits(self.written, bytes.len())?;
        self.store(self.written, bytes)?;
        self.written = end;
        Ok(())
    }

    fn write_at(&mut self, offset: usize, bytes: &[u8]) -> io::Result<()> {
        let end = self.check_fits(offset, bytes.len())?;
        self.store(offset, bytes)?;
        self.written = self.written.max(end);
        Ok(())
    }

    fn read_from_file(
        &mut self,
        file: BorrowedFd<'_>,
        offset: u64,
        len: usize,
    ) -> io::Result<usize> {
        let target = len.min(self.capacity() - self.written);
        let read = transfer_all(target, offset, |done, file_offset| {
            let targets: Vec<GuestRange> = self.segments.slice(self.written + done, target - done);
            self.memory.read_file_into(file, file_offset, &targets)
        })?;
        self.written += read;
        Ok(read)
    }
}

/// Repeats `step` over short transfers until `target` bytes moved, the file ends, or it fails. An
/// error after some progress is held back: the caller sees the progress, and the next call
/// reports the error if it persists.
fn transfer_all(
    target: usize,
    offset: u64,
    mut step: impl FnMut(usize, libc::off_t) -> io::Result<usize>,
) -> io::Result<usize> {
    let mut done = 0;
    while done < target {
        let file_offset = offset
            .checked_add(done as u64)
            .and_then(|end| libc::off_t::try_from(end).ok())
            .ok_or(io::ErrorKind::InvalidInput)?;
        match step(done, file_offset) {
            Ok(0) => break,
            Ok(count) => done += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) if done > 0 => break,
            Err(error) => return Err(error),
        }
    }
    Ok(done)
}

#[cfg(test)]
#[path = "body_tests.rs"]
mod tests;
