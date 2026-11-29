//! File handles and data: opening, reading, writing, listing.

use std::os::fd::AsFd;

use nix::errno::Errno;

use crate::transport::{ReplyBody, RequestBody};
use crate::tree::{Name, NodeId};

use super::abi::{InHeader, MAX_READ_BYTES, MAX_WRITE_BYTES, OUT_HEADER_BYTES, WRITE_IN_BYTES};
use super::args::Args;
use super::wire::{self, DirReply};
use super::{FuseServer, flags, write_payload};

struct ReadArgs {
    fh: u64,
    offset: u64,
    size: usize,
}

/// `fuse_read_in`, which `fuse_write_in` matches in layout.
fn read_args(args: &mut Args<'_>) -> Result<ReadArgs, Errno> {
    let fh = args.u64()?;
    let offset = args.u64()?;
    let size = args.u32()? as usize;
    args.skip(4 + 8 + 4 + 4)?;
    args.finish()?;
    Ok(ReadArgs { fh, offset, size })
}

fn checked_offset(offset: u64, size: usize) -> Result<u64, Errno> {
    let end = offset.checked_add(size as u64).ok_or(Errno::EFBIG)?;
    if i64::try_from(end).is_err() {
        return Err(Errno::EFBIG);
    }
    Ok(offset)
}

impl FuseServer {
    pub(super) fn open(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let guest_flags = args.u32()?;
        args.skip(4)?;
        args.finish()?;
        let fh = self.tree.open(node, flags::open_flags(guest_flags)?)?;
        self.write_new_handle(fh, &wire::open_out(fh), reply, false)
    }

    pub(super) fn create(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let guest_flags = args.u32()?;
        let mode = args.u32()?;
        let umask = args.u32()?;
        args.skip(4)?;
        let name = Name::new(args.last_string()?)?;
        let flags = flags::open_flags(guest_flags)?;
        let (entry, fh) = self.tree.create(node, name, flags, mode, umask)?;
        let mut bytes = wire::entry_out(&entry);
        bytes.extend_from_slice(&wire::open_out(fh));
        self.write_new_handle(fh, &bytes, reply, false)
    }

    /// A handle the guest never hears about would stay open forever.
    fn write_new_handle(
        &self,
        fh: u64,
        bytes: &[u8],
        reply: &mut dyn ReplyBody,
        is_directory: bool,
    ) -> Result<(), Errno> {
        let written = write_payload(reply, bytes);
        if written.is_err() {
            let _ = if is_directory {
                self.tree.release_directory(fh)
            } else {
                self.tree.release(fh)
            };
        }
        written
    }

    pub(super) fn read(
        &self,
        header: &InHeader,
        bytes: &[u8],
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let arguments = read_args(&mut Args::new(bytes))?;
        if arguments.size > MAX_READ_BYTES {
            return Err(Errno::EINVAL);
        }
        let mut offset = checked_offset(arguments.offset, arguments.size)?;
        let fd = self.tree.file_for_read(header.node, arguments.fh)?;
        let capacity = reply.capacity().saturating_sub(OUT_HEADER_BYTES);
        let mut remaining = arguments.size.min(capacity);
        let mut total = 0;
        while remaining > 0 {
            match reply.read_from_file(fd.as_fd(), offset, remaining) {
                Ok(0) => break,
                Ok(read) => {
                    total += read;
                    offset += read as u64;
                    remaining = remaining.saturating_sub(read);
                }
                // After some data, a short read tells the truth; the next read reports the error.
                Err(_) if total > 0 => break,
                Err(error) => return Err(host_errno(&error)),
            }
        }
        Ok(())
    }

    pub(super) fn write(
        &self,
        header: &InHeader,
        request: &mut dyn RequestBody,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        if request.remaining() < WRITE_IN_BYTES {
            return Err(Errno::EINVAL);
        }
        let mut bytes = [0; WRITE_IN_BYTES];
        request
            .read_exact(&mut bytes)
            .map_err(|error| host_errno(&error))?;
        let arguments = read_args(&mut Args::new(&bytes))?;
        if arguments.size > MAX_WRITE_BYTES || arguments.size != request.remaining() {
            return Err(Errno::EINVAL);
        }
        checked_offset(arguments.offset, arguments.size)?;
        let (fd, offset) = self
            .tree
            .write_position(header.node, arguments.fh, arguments.offset)?;
        let mut offset = checked_offset(offset, arguments.size)?;
        let mut remaining = arguments.size;
        let mut total = 0;
        while remaining > 0 {
            match request.write_to_file(fd.as_fd(), offset, remaining) {
                Ok(0) => break,
                Ok(written) => {
                    total += written;
                    offset += written as u64;
                    remaining = remaining.saturating_sub(written);
                }
                Err(_) if total > 0 => break,
                Err(error) => return Err(host_errno(&error)),
            }
        }
        write_payload(reply, &wire::size_out(total as u32))
    }

    pub(super) fn release(&self, args: &mut Args<'_>, is_directory: bool) -> Result<(), Errno> {
        let fh = args.u64()?;
        args.skip(4 + 4 + 8)?;
        args.finish()?;
        if is_directory {
            self.tree.release_directory(fh)
        } else {
            self.tree.release(fh)
        }
    }

    pub(super) fn flush(&self, node: NodeId, args: &mut Args<'_>) -> Result<(), Errno> {
        let fh = args.u64()?;
        args.skip(4 + 4 + 8)?;
        args.finish()?;
        self.tree.flush(node, fh)
    }

    pub(super) fn fsync(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        is_directory: bool,
    ) -> Result<(), Errno> {
        let fh = args.u64()?;
        args.skip(4 + 4)?;
        args.finish()?;
        if is_directory {
            self.tree.sync_directory(node, fh)
        } else {
            self.tree.sync_file(node, fh)
        }
    }

    pub(super) fn open_directory(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        args.skip(4 + 4)?;
        args.finish()?;
        let fh = self.tree.open_directory(node)?;
        self.write_new_handle(fh, &wire::open_out(fh), reply, true)
    }

    pub(super) fn read_directory(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
        is_plus: bool,
    ) -> Result<(), Errno> {
        let arguments = read_args(args)?;
        if arguments.size > MAX_READ_BYTES {
            return Err(Errno::EINVAL);
        }
        let capacity = reply.capacity().saturating_sub(OUT_HEADER_BYTES);
        let mut listing = DirReply::new(arguments.size.min(capacity), is_plus);
        self.tree
            .read_directory(node, arguments.fh, arguments.offset, is_plus, &mut listing)?;
        write_payload(reply, &listing.into_bytes())
    }

    pub(super) fn fallocate(&self, node: NodeId, args: &mut Args<'_>) -> Result<(), Errno> {
        let fh = args.u64()?;
        let offset = args.u64()?;
        let length = args.u64()?;
        let mode = args.u32()?;
        args.skip(4)?;
        args.finish()?;
        if mode != 0 {
            return Err(Errno::EOPNOTSUPP);
        }
        self.tree.allocate(node, fh, offset, length)
    }

    pub(super) fn lseek(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let fh = args.u64()?;
        let offset = args.u64()?;
        let whence = flags::whence(args.u32()?)?;
        args.skip(4)?;
        args.finish()?;
        let result = self.tree.seek(node, fh, offset, whence)?;
        write_payload(reply, &wire::offset_out(result))
    }
}

fn host_errno(error: &std::io::Error) -> Errno {
    error.raw_os_error().map_or(Errno::EIO, Errno::from_raw)
}
