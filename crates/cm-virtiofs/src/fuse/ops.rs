//! Requests whose arguments are small enough to copy out in one piece.

use std::sync::atomic::Ordering;

use nix::errno::Errno;

use crate::transport::{ReplyBody, RequestBody};
use crate::tree::{Name, NodeId, SetAttr, TimeChange, XattrWrite};

use super::abi::{
    GETATTR_FH, InHeader, MAJOR, MAX_PAGES, MAX_READAHEAD_BYTES, MAX_WRITE_BYTES, MIN_MINOR, MINOR,
    init, opcode, set_attr,
};
use super::args::Args;
use super::flags;
use super::wire::{self, Writer};
use super::{FuseServer, read_arguments, write_payload};

const INIT_IN_MIN_BYTES: usize = 16;
const INIT_OUT_BYTES: usize = 64;
/// What the guest may run in the background at once. The virtqueue is the real limit.
const MAX_BACKGROUND: u16 = 256;
const CONGESTION_THRESHOLD: u16 = 192;
const WANTED_INIT_FLAGS: u32 = init::ASYNC_READ
    | init::BIG_WRITES
    | init::AUTO_INVAL_DATA
    | init::DO_READDIRPLUS
    | init::READDIRPLUS_AUTO
    | init::PARALLEL_DIROPS
    | init::MAX_PAGES
    | init::CACHE_SYMLINKS;

impl FuseServer {
    /// Firmware may INIT and DESTROY before the kernel does. Each INIT starts a clean session.
    pub(super) fn init(
        &self,
        request: &mut dyn RequestBody,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let bytes = read_arguments(request)?;
        if bytes.len() < INIT_IN_MIN_BYTES {
            return Err(Errno::EINVAL);
        }
        let mut args = Args::new(&bytes);
        let major = args.u32()?;
        let minor = args.u32()?;
        let max_readahead = args.u32()?;
        let guest_flags = args.u32()?;
        if major < MAJOR {
            return Err(Errno::EPROTO);
        }
        if major > MAJOR {
            // The protocol's way to ask the kernel to try again with our major version.
            let reply_bytes = Writer::with_capacity(INIT_OUT_BYTES)
                .u32(MAJOR)
                .u32(MINOR)
                .zeros(INIT_OUT_BYTES - 8)
                .0;
            return write_payload(reply, &reply_bytes);
        }
        if minor < MIN_MINOR {
            return Err(Errno::EPROTO);
        }
        self.tree.reset();
        self.is_initialized.store(true, Ordering::Release);
        let reply_bytes = Writer::with_capacity(INIT_OUT_BYTES)
            .u32(MAJOR)
            .u32(minor.min(MINOR))
            .u32(max_readahead.min(MAX_READAHEAD_BYTES))
            .u32(guest_flags & WANTED_INIT_FLAGS)
            .u16(MAX_BACKGROUND)
            .u16(CONGESTION_THRESHOLD)
            .u32(MAX_WRITE_BYTES as u32)
            .u32(1) // time_gran: nanoseconds
            .u16(MAX_PAGES)
            .zeros(INIT_OUT_BYTES - 30)
            .0;
        write_payload(reply, &reply_bytes)
    }

    pub(super) fn dispatch_buffered(
        &self,
        header: &InHeader,
        bytes: &[u8],
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let mut args = Args::new(bytes);
        let node = header.node;
        match header.opcode {
            opcode::LOOKUP => self.lookup(node, &mut args, reply),
            opcode::GETATTR => self.get_attr(node, &mut args, reply),
            opcode::SETATTR => self.set_attr(node, &mut args, reply),
            opcode::READLINK => {
                args.finish()?;
                write_payload(reply, &self.tree.read_link(node)?)
            }
            opcode::SYMLINK => self.symlink(node, &mut args, reply),
            opcode::MKNOD => self.mknod(node, &mut args, reply),
            opcode::MKDIR => self.mkdir(node, &mut args, reply),
            opcode::UNLINK => self.tree.unlink(node, Name::new(args.last_string()?)?),
            opcode::RMDIR => self
                .tree
                .remove_directory(node, Name::new(args.last_string()?)?),
            opcode::RENAME => self.rename(node, &mut args, false),
            opcode::RENAME2 => self.rename(node, &mut args, true),
            opcode::LINK => self.link(node, &mut args, reply),
            opcode::STATFS => {
                args.finish()?;
                write_payload(
                    reply,
                    &wire::statfs_out(&self.tree.file_system_stats(node)?),
                )
            }
            opcode::SETXATTR => self.set_xattr(node, &mut args),
            opcode::GETXATTR => self.get_xattr(node, &mut args, reply),
            opcode::LISTXATTR => self.list_xattr(node, &mut args, reply),
            opcode::REMOVEXATTR => self.tree.remove_xattr(node, args.last_string()?),
            opcode::ACCESS => {
                let mask = args.u32()?;
                args.skip(4)?;
                args.finish()?;
                self.tree.check_access(node, mask)
            }
            opcode::OPEN => self.open(node, &mut args, reply),
            opcode::CREATE => self.create(node, &mut args, reply),
            opcode::RELEASE => self.release(&mut args, false),
            opcode::RELEASEDIR => self.release(&mut args, true),
            opcode::FLUSH => self.flush(node, &mut args),
            opcode::FSYNC => self.fsync(node, &mut args, false),
            opcode::FSYNCDIR => self.fsync(node, &mut args, true),
            opcode::OPENDIR => self.open_directory(node, &mut args, reply),
            opcode::READDIR => self.read_directory(node, &mut args, reply, false),
            opcode::READDIRPLUS => self.read_directory(node, &mut args, reply, true),
            opcode::FALLOCATE => self.fallocate(node, &mut args),
            opcode::LSEEK => self.lseek(node, &mut args, reply),
            _ => Err(Errno::ENOSYS),
        }
    }

    fn lookup(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let name = args.last_string()?;
        // Export support was not negotiated, so the kernel has no business asking for these.
        if name == b"." || name == b".." {
            return Err(Errno::ENOENT);
        }
        let entry = self.tree.lookup(node, Name::new(name)?)?;
        write_payload(reply, &wire::entry_out(&entry))
    }

    fn get_attr(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let flags = args.u32()?;
        args.skip(4)?;
        let fh = args.u64()?;
        args.finish()?;
        let fh = (flags & GETATTR_FH != 0).then_some(fh);
        write_payload(reply, &wire::attr_out(&self.tree.get_attr(node, fh)?))
    }

    fn set_attr(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let valid = args.u32()?;
        args.skip(4)?;
        let fh = args.u64()?;
        let size = args.u64()?;
        args.skip(8)?; // lock_owner
        let atime = args.u64()?;
        let mtime = args.u64()?;
        args.skip(8)?; // ctime: macOS has no way to set it
        let atime_nanos = args.u32()?;
        let mtime_nanos = args.u32()?;
        args.skip(4)?;
        let mode = args.u32()?;
        args.skip(4)?;
        let uid = args.u32()?;
        let gid = args.u32()?;
        args.skip(4)?;
        args.finish()?;

        let is_set = |bit: u32| valid & bit != 0;
        let time = |bit: u32, now_bit: u32, seconds: u64, nanos: u32| {
            is_set(bit).then(|| {
                if is_set(now_bit) {
                    TimeChange::Now
                } else {
                    TimeChange::At {
                        seconds: seconds as i64,
                        nanos,
                    }
                }
            })
        };
        let change = SetAttr {
            mode: is_set(set_attr::MODE).then_some(mode),
            uid: is_set(set_attr::UID).then_some(uid),
            gid: is_set(set_attr::GID).then_some(gid),
            size: is_set(set_attr::SIZE).then_some(size),
            atime: time(set_attr::ATIME, set_attr::ATIME_NOW, atime, atime_nanos),
            mtime: time(set_attr::MTIME, set_attr::MTIME_NOW, mtime, mtime_nanos),
            fh: is_set(set_attr::FH).then_some(fh),
        };
        write_payload(reply, &wire::attr_out(&self.tree.set_attr(node, &change)?))
    }

    fn symlink(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let name = Name::new(args.string()?)?;
        let target = args.last_string()?;
        if target.is_empty() {
            return Err(Errno::EINVAL);
        }
        let entry = self.tree.make_symlink(node, name, target)?;
        write_payload(reply, &wire::entry_out(&entry))
    }

    fn mknod(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let mode = args.u32()?;
        args.skip(4)?; // rdev: devices are refused
        let umask = args.u32()?;
        args.skip(4)?;
        let name = Name::new(args.last_string()?)?;
        let entry = self.tree.make_node(node, name, mode, umask)?;
        write_payload(reply, &wire::entry_out(&entry))
    }

    fn mkdir(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let mode = args.u32()?;
        let umask = args.u32()?;
        let name = Name::new(args.last_string()?)?;
        let entry = self.tree.make_directory(node, name, mode, umask)?;
        write_payload(reply, &wire::entry_out(&entry))
    }

    fn rename(&self, node: NodeId, args: &mut Args<'_>, has_flags: bool) -> Result<(), Errno> {
        let new_parent = args.u64()?;
        let guest_flags = if has_flags {
            let guest_flags = args.u32()?;
            args.skip(4)?;
            guest_flags
        } else {
            0
        };
        let old_name = Name::new(args.string()?)?;
        let new_name = Name::new(args.last_string()?)?;
        let mode = flags::rename_mode(guest_flags)?;
        self.tree.require_shown(new_parent)?;
        self.tree.rename(node, old_name, new_parent, new_name, mode)
    }

    fn link(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let source = args.u64()?;
        let name = Name::new(args.last_string()?)?;
        self.tree.require_shown(source)?;
        let entry = self.tree.link(source, node, name)?;
        write_payload(reply, &wire::entry_out(&entry))
    }

    fn set_xattr(&self, node: NodeId, args: &mut Args<'_>) -> Result<(), Errno> {
        // The short form: SETXATTR_EXT was not negotiated.
        let size = args.u32()? as usize;
        let guest_flags = args.u32()?;
        let name = args.string()?;
        let value = args.bytes(size)?;
        args.finish()?;
        let flags = flags::xattr_flags(guest_flags)?;
        self.tree.set_xattr(node, XattrWrite { name, value, flags })
    }

    fn get_xattr(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let capacity = args.u32()? as usize;
        args.skip(4)?;
        let name = args.last_string()?;
        if capacity == 0 {
            let size = self.tree.xattr_size(node, name)?;
            return write_payload(reply, &wire::size_out(size as u32));
        }
        write_payload(reply, &self.tree.get_xattr(node, name, capacity)?)
    }

    fn list_xattr(
        &self,
        node: NodeId,
        args: &mut Args<'_>,
        reply: &mut dyn ReplyBody,
    ) -> Result<(), Errno> {
        let capacity = args.u32()? as usize;
        args.skip(4)?;
        args.finish()?;
        let names = self.tree.list_xattr(node)?;
        if capacity == 0 {
            return write_payload(reply, &wire::size_out(names.len() as u32));
        }
        if names.len() > capacity {
            return Err(Errno::ERANGE);
        }
        write_payload(reply, &names)
    }
}
