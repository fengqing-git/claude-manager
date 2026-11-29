//! Encodes each request the way the guest kernel does, and decodes its reply.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_virtiofs::fuse::FuseServer;
use cm_virtiofs::tree::{Owner, SharedTree};
use cm_virtiofs::{Handler, ReplyBody};

use super::{
    Attr, DirEntry, Entry, GID, SetAttrIn, TestReply, TestRequest, UID, in_header, op, open,
    parse_attr, parse_dirents, parse_entry, read_in, shares_of, u32_at, u64_at, with_nul,
};

pub struct Fs {
    pub server: FuseServer,
    pub tree: Arc<SharedTree>,
    unique: AtomicU64,
}

impl Fs {
    /// A started session with no shares yet.
    pub fn new() -> Self {
        Self::started(SharedTree::new(Owner { uid: UID, gid: GID }))
    }

    /// The same, keeping the guest from seeing `hidden` inside any share.
    pub fn with_hidden(hidden: Vec<PathBuf>) -> Self {
        Self::started(SharedTree::with_hidden(
            Owner { uid: UID, gid: GID },
            hidden,
        ))
    }

    fn started(tree: Arc<SharedTree>) -> Self {
        let fs = Self {
            server: FuseServer::new(tree.clone()),
            tree,
            unique: AtomicU64::new(1),
        };
        fs.init().expect("INIT");
        fs
    }

    pub fn raw(&self, bytes: Vec<u8>, capacity: usize) -> (bool, TestReply) {
        let mut request = TestRequest::new(bytes);
        let mut reply = TestReply::new(capacity);
        let replied = self.server.handle(&mut request, &mut reply);
        (replied, reply)
    }

    /// Sends a well-formed request, checks the reply header, and returns the payload or errno.
    pub fn call(&self, opcode: u32, node: u64, args: &[u8]) -> Result<Vec<u8>, i32> {
        self.call_with_capacity(opcode, node, args, (1 << 20) + 4096)
    }

    pub fn call_with_capacity(
        &self,
        opcode: u32,
        node: u64,
        args: &[u8],
        capacity: usize,
    ) -> Result<Vec<u8>, i32> {
        let unique = self.unique.fetch_add(1, Ordering::Relaxed);
        let mut bytes = in_header(opcode, unique, node, 40 + args.len() as u32);
        bytes.extend_from_slice(args);
        let (replied, reply) = self.raw(bytes, capacity);
        assert!(replied, "opcode {opcode} should have a reply");
        let reply = reply.bytes();
        assert!(
            reply.len() >= 16,
            "opcode {opcode}: reply of {} bytes",
            reply.len()
        );
        let length = u32_at(reply, 0) as usize;
        let error = i32::from_le_bytes(reply[4..8].try_into().expect("four bytes"));
        assert_eq!(u64_at(reply, 8), unique, "opcode {opcode}: unique");
        if error != 0 {
            assert!(error < 0, "opcode {opcode}: error {error} must be negative");
            assert_eq!(
                length, 16,
                "opcode {opcode}: error reply is the header alone"
            );
            return Err(-error);
        }
        assert_eq!(length, reply.len(), "opcode {opcode}: reply length");
        Ok(reply[16..].to_vec())
    }

    /// Sends a request that must not be answered.
    pub fn send_no_reply(&self, opcode: u32, node: u64, args: &[u8]) {
        let unique = self.unique.fetch_add(1, Ordering::Relaxed);
        let mut bytes = in_header(opcode, unique, node, 40 + args.len() as u32);
        bytes.extend_from_slice(args);
        let (replied, reply) = self.raw(bytes, 4096);
        assert!(!replied, "opcode {opcode} must not have a reply");
        assert_eq!(
            reply.written(),
            0,
            "opcode {opcode} must not write anything"
        );
    }

    pub fn init_with(&self, major: u32, minor: u32, flags: u32) -> Result<Vec<u8>, i32> {
        let mut args = Vec::new();
        args.extend_from_slice(&major.to_le_bytes());
        args.extend_from_slice(&minor.to_le_bytes());
        args.extend_from_slice(&(4u32 << 20).to_le_bytes());
        args.extend_from_slice(&flags.to_le_bytes());
        args.extend_from_slice(&[0; 48]);
        self.call(op::INIT, 0, &args)
    }

    pub fn init(&self) -> Result<Vec<u8>, i32> {
        self.init_with(7, 41, u32::MAX)
    }

    pub fn share(&self, shares: &[(&str, &Path, bool)]) {
        self.tree.replace(shares_of(shares)).expect("replace");
    }

    pub fn lookup(&self, parent: u64, name: &str) -> Result<Entry, i32> {
        let reply = self.call(op::LOOKUP, parent, &with_nul(name))?;
        assert_eq!(reply.len(), 128);
        Ok(parse_entry(&reply))
    }

    pub fn forget(&self, node: u64, count: u64) {
        self.send_no_reply(op::FORGET, node, &count.to_le_bytes());
    }

    pub fn get_attr(&self, node: u64) -> Result<Attr, i32> {
        let reply = self.call(op::GETATTR, node, &[0; 16])?;
        assert_eq!(reply.len(), 104);
        Ok(parse_attr(&reply[16..]))
    }

    pub fn get_attr_fh(&self, node: u64, fh: u64) -> Result<Attr, i32> {
        let mut args = vec![1, 0, 0, 0, 0, 0, 0, 0];
        args.extend_from_slice(&fh.to_le_bytes());
        let reply = self.call(op::GETATTR, node, &args)?;
        Ok(parse_attr(&reply[16..]))
    }

    pub fn set_attr(&self, node: u64, change: SetAttrIn) -> Result<Attr, i32> {
        let reply = self.call(op::SETATTR, node, &change.encode())?;
        Ok(parse_attr(&reply[16..]))
    }

    pub fn create_full(
        &self,
        parent: u64,
        name: &str,
        flags: u32,
        mode: u32,
        umask: u32,
    ) -> Result<(Entry, u64), i32> {
        let mut args = Vec::new();
        args.extend_from_slice(&flags.to_le_bytes());
        args.extend_from_slice(&mode.to_le_bytes());
        args.extend_from_slice(&umask.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&with_nul(name));
        let reply = self.call(op::CREATE, parent, &args)?;
        assert_eq!(reply.len(), 128 + 16);
        Ok((parse_entry(&reply), u64_at(&reply, 128)))
    }

    pub fn create(&self, parent: u64, name: &str) -> Result<(Entry, u64), i32> {
        self.create_full(parent, name, open::RDWR, 0o644, 0)
    }

    pub fn open(&self, node: u64, flags: u32) -> Result<u64, i32> {
        let mut args = flags.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 4]);
        let reply = self.call(op::OPEN, node, &args)?;
        assert_eq!(reply.len(), 16);
        Ok(u64_at(&reply, 0))
    }

    pub fn read(&self, node: u64, fh: u64, offset: u64, size: u32) -> Result<Vec<u8>, i32> {
        self.call(op::READ, node, &read_in(fh, offset, size))
    }

    pub fn write(&self, node: u64, fh: u64, offset: u64, data: &[u8]) -> Result<u32, i32> {
        let mut args = read_in(fh, offset, data.len() as u32);
        args.extend_from_slice(data);
        let reply = self.call(op::WRITE, node, &args)?;
        assert_eq!(reply.len(), 8);
        Ok(u32_at(&reply, 0))
    }

    pub fn release(&self, node: u64, fh: u64) -> Result<(), i32> {
        let mut args = fh.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 16]);
        self.call(op::RELEASE, node, &args).map(drop)
    }

    pub fn open_dir(&self, node: u64) -> Result<u64, i32> {
        let reply = self.call(op::OPENDIR, node, &[0; 8])?;
        Ok(u64_at(&reply, 0))
    }

    pub fn release_dir(&self, node: u64, fh: u64) -> Result<(), i32> {
        let mut args = fh.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 16]);
        self.call(op::RELEASEDIR, node, &args).map(drop)
    }

    pub fn read_dir(
        &self,
        node: u64,
        fh: u64,
        offset: u64,
        size: u32,
    ) -> Result<Vec<DirEntry>, i32> {
        let reply = self.call(op::READDIR, node, &read_in(fh, offset, size))?;
        Ok(parse_dirents(&reply, false))
    }

    pub fn read_dir_plus(
        &self,
        node: u64,
        fh: u64,
        offset: u64,
        size: u32,
    ) -> Result<Vec<DirEntry>, i32> {
        let reply = self.call(op::READDIRPLUS, node, &read_in(fh, offset, size))?;
        Ok(parse_dirents(&reply, true))
    }

    pub fn mkdir(&self, parent: u64, name: &str, mode: u32, umask: u32) -> Result<Entry, i32> {
        let mut args = mode.to_le_bytes().to_vec();
        args.extend_from_slice(&umask.to_le_bytes());
        args.extend_from_slice(&with_nul(name));
        Ok(parse_entry(&self.call(op::MKDIR, parent, &args)?))
    }

    pub fn mknod(&self, parent: u64, name: &str, mode: u32, umask: u32) -> Result<Entry, i32> {
        let mut args = mode.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&umask.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&with_nul(name));
        Ok(parse_entry(&self.call(op::MKNOD, parent, &args)?))
    }

    pub fn symlink(&self, parent: u64, name: &str, target: &str) -> Result<Entry, i32> {
        let mut args = with_nul(name);
        args.extend_from_slice(&with_nul(target));
        Ok(parse_entry(&self.call(op::SYMLINK, parent, &args)?))
    }

    pub fn read_link(&self, node: u64) -> Result<String, i32> {
        let reply = self.call(op::READLINK, node, &[])?;
        Ok(String::from_utf8(reply).expect("utf-8 target"))
    }

    pub fn link(&self, node: u64, new_parent: u64, new_name: &str) -> Result<Entry, i32> {
        let mut args = node.to_le_bytes().to_vec();
        args.extend_from_slice(&with_nul(new_name));
        Ok(parse_entry(&self.call(op::LINK, new_parent, &args)?))
    }

    pub fn unlink(&self, parent: u64, name: &str) -> Result<(), i32> {
        self.call(op::UNLINK, parent, &with_nul(name)).map(drop)
    }

    pub fn rmdir(&self, parent: u64, name: &str) -> Result<(), i32> {
        self.call(op::RMDIR, parent, &with_nul(name)).map(drop)
    }

    pub fn rename(
        &self,
        parent: u64,
        name: &str,
        new_parent: u64,
        new_name: &str,
    ) -> Result<(), i32> {
        let mut args = new_parent.to_le_bytes().to_vec();
        args.extend_from_slice(&with_nul(name));
        args.extend_from_slice(&with_nul(new_name));
        self.call(op::RENAME, parent, &args).map(drop)
    }

    pub fn rename2(
        &self,
        parent: u64,
        name: &str,
        new_parent: u64,
        new_name: &str,
        flags: u32,
    ) -> Result<(), i32> {
        let mut args = new_parent.to_le_bytes().to_vec();
        args.extend_from_slice(&flags.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&with_nul(name));
        args.extend_from_slice(&with_nul(new_name));
        self.call(op::RENAME2, parent, &args).map(drop)
    }

    pub fn set_xattr(&self, node: u64, name: &str, value: &[u8], flags: u32) -> Result<(), i32> {
        let mut args = (value.len() as u32).to_le_bytes().to_vec();
        args.extend_from_slice(&flags.to_le_bytes());
        args.extend_from_slice(&with_nul(name));
        args.extend_from_slice(value);
        self.call(op::SETXATTR, node, &args).map(drop)
    }

    pub fn get_xattr(&self, node: u64, name: &str, size: u32) -> Result<Vec<u8>, i32> {
        let mut args = size.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&with_nul(name));
        self.call(op::GETXATTR, node, &args)
    }

    pub fn list_xattr(&self, node: u64, size: u32) -> Result<Vec<u8>, i32> {
        let mut args = size.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 4]);
        self.call(op::LISTXATTR, node, &args)
    }

    pub fn remove_xattr(&self, node: u64, name: &str) -> Result<(), i32> {
        self.call(op::REMOVEXATTR, node, &with_nul(name)).map(drop)
    }

    pub fn fallocate(
        &self,
        node: u64,
        fh: u64,
        offset: u64,
        length: u64,
        mode: u32,
    ) -> Result<(), i32> {
        let mut args = fh.to_le_bytes().to_vec();
        args.extend_from_slice(&offset.to_le_bytes());
        args.extend_from_slice(&length.to_le_bytes());
        args.extend_from_slice(&mode.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        self.call(op::FALLOCATE, node, &args).map(drop)
    }

    pub fn lseek(&self, node: u64, fh: u64, offset: u64, whence: u32) -> Result<u64, i32> {
        let mut args = fh.to_le_bytes().to_vec();
        args.extend_from_slice(&offset.to_le_bytes());
        args.extend_from_slice(&whence.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        Ok(u64_at(&self.call(op::LSEEK, node, &args)?, 0))
    }

    pub fn access(&self, node: u64, mask: u32) -> Result<(), i32> {
        let mut args = mask.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 4]);
        self.call(op::ACCESS, node, &args).map(drop)
    }

    pub fn fsync(&self, node: u64, fh: u64) -> Result<(), i32> {
        let mut args = fh.to_le_bytes().to_vec();
        args.extend_from_slice(&[0; 8]);
        self.call(op::FSYNC, node, &args).map(drop)
    }
}
