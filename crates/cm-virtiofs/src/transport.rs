//! The boundary between the virtqueue transport and the FUSE server.

use std::io;
use std::os::fd::BorrowedFd;

/// What the guest sent, in order. Bytes are copied out exactly once, because the guest can
/// change its memory at any time.
pub trait RequestBody {
    fn remaining(&self) -> usize;

    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<()>;

    /// Writes up to `len` bytes straight from guest memory to `file` at `offset`, and returns
    /// how many were written.
    fn write_to_file(&mut self, file: BorrowedFd<'_>, offset: u64, len: usize)
    -> io::Result<usize>;
}

/// Where the reply goes. It starts at offset 0 of the guest's writable buffers.
pub trait ReplyBody {
    fn capacity(&self) -> usize;

    /// The furthest offset written so far: the length reported to the guest.
    fn written(&self) -> usize;

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Overwrites already reserved bytes, for a header whose length is only known at the end.
    fn write_at(&mut self, offset: usize, bytes: &[u8]) -> io::Result<()>;

    /// Reads up to `len` bytes from `file` at `offset` straight into guest memory, and returns
    /// how many were read.
    fn read_from_file(
        &mut self,
        file: BorrowedFd<'_>,
        offset: u64,
        len: usize,
    ) -> io::Result<usize>;
}

/// Handles one request. Called from several threads at once.
pub trait Handler: Send + Sync {
    /// Returns false when the request needs no reply (FORGET, for example); the transport then
    /// reports a used length of 0.
    fn handle(&self, request: &mut dyn RequestBody, reply: &mut dyn ReplyBody) -> bool;
}
