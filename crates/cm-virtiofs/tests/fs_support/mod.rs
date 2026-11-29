//! Drives `FuseServer` the way the transport does, with really encoded FUSE requests and in-memory
//! buffers. Included by the `fs_*` tests with `#[path]`.
#![cfg(target_os = "macos")]
#![allow(dead_code)]

mod client;

use std::fs;
use std::io;
use std::os::fd::BorrowedFd;
use std::path::{Path, PathBuf};

use cm_virtiofs::tree::Share;
use cm_virtiofs::{ReplyBody, RequestBody};

pub use client::Fs;

pub const UID: u32 = 1000;
pub const GID: u32 = 20;
pub const ROOT: u64 = 1;

/// Linux errno values, which is what the guest must see.
pub mod linux {
    pub const EPERM: i32 = 1;
    pub const ENOENT: i32 = 2;
    pub const EIO: i32 = 5;
    pub const ENXIO: i32 = 6;
    pub const EBADF: i32 = 9;
    pub const EACCES: i32 = 13;
    pub const EEXIST: i32 = 17;
    pub const EXDEV: i32 = 18;
    pub const ENOTDIR: i32 = 20;
    pub const EISDIR: i32 = 21;
    pub const EINVAL: i32 = 22;
    pub const EROFS: i32 = 30;
    pub const ERANGE: i32 = 34;
    pub const ENAMETOOLONG: i32 = 36;
    pub const ENOSYS: i32 = 38;
    pub const ENOTEMPTY: i32 = 39;
    pub const ELOOP: i32 = 40;
    pub const ENODATA: i32 = 61;
    pub const EPROTO: i32 = 71;
    pub const EOPNOTSUPP: i32 = 95;
    pub const ESTALE: i32 = 116;
}

/// Linux open flags, as a guest sends them.
pub mod open {
    pub const RDONLY: u32 = 0;
    pub const WRONLY: u32 = 0o1;
    pub const RDWR: u32 = 0o2;
    pub const CREAT: u32 = 0o100;
    pub const EXCL: u32 = 0o200;
    pub const TRUNC: u32 = 0o1000;
    pub const APPEND: u32 = 0o2000;
}

pub mod op {
    pub const LOOKUP: u32 = 1;
    pub const FORGET: u32 = 2;
    pub const GETATTR: u32 = 3;
    pub const SETATTR: u32 = 4;
    pub const READLINK: u32 = 5;
    pub const SYMLINK: u32 = 6;
    pub const MKNOD: u32 = 8;
    pub const MKDIR: u32 = 9;
    pub const UNLINK: u32 = 10;
    pub const RMDIR: u32 = 11;
    pub const RENAME: u32 = 12;
    pub const LINK: u32 = 13;
    pub const OPEN: u32 = 14;
    pub const READ: u32 = 15;
    pub const WRITE: u32 = 16;
    pub const STATFS: u32 = 17;
    pub const RELEASE: u32 = 18;
    pub const FSYNC: u32 = 20;
    pub const SETXATTR: u32 = 21;
    pub const GETXATTR: u32 = 22;
    pub const LISTXATTR: u32 = 23;
    pub const REMOVEXATTR: u32 = 24;
    pub const FLUSH: u32 = 25;
    pub const INIT: u32 = 26;
    pub const OPENDIR: u32 = 27;
    pub const READDIR: u32 = 28;
    pub const RELEASEDIR: u32 = 29;
    pub const FSYNCDIR: u32 = 30;
    pub const ACCESS: u32 = 34;
    pub const CREATE: u32 = 35;
    pub const INTERRUPT: u32 = 36;
    pub const DESTROY: u32 = 38;
    pub const BATCH_FORGET: u32 = 42;
    pub const FALLOCATE: u32 = 43;
    pub const READDIRPLUS: u32 = 44;
    pub const RENAME2: u32 = 45;
    pub const LSEEK: u32 = 46;
}

pub struct TestRequest {
    bytes: Vec<u8>,
    position: usize,
}

impl TestRequest {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes, position: 0 }
    }
}

impl RequestBody for TestRequest {
    fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<()> {
        if out.len() > self.remaining() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        out.copy_from_slice(&self.bytes[self.position..self.position + out.len()]);
        self.position += out.len();
        Ok(())
    }

    fn write_to_file(
        &mut self,
        file: BorrowedFd<'_>,
        offset: u64,
        len: usize,
    ) -> io::Result<usize> {
        let len = len.min(self.remaining());
        let chunk = &self.bytes[self.position..self.position + len];
        let written = nix::sys::uio::pwrite(file, chunk, offset as i64)?;
        self.position += written;
        Ok(written)
    }
}

pub struct TestReply {
    bytes: Vec<u8>,
    capacity: usize,
}

impl TestReply {
    pub fn new(capacity: usize) -> Self {
        Self {
            bytes: Vec::new(),
            capacity,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl ReplyBody for TestReply {
    fn capacity(&self) -> usize {
        self.capacity
    }

    fn written(&self) -> usize {
        self.bytes.len()
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.bytes.len() + bytes.len() > self.capacity {
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn write_at(&mut self, offset: usize, bytes: &[u8]) -> io::Result<()> {
        let end = offset + bytes.len();
        if end > self.bytes.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.bytes[offset..end].copy_from_slice(bytes);
        Ok(())
    }

    fn read_from_file(
        &mut self,
        file: BorrowedFd<'_>,
        offset: u64,
        len: usize,
    ) -> io::Result<usize> {
        let len = len.min(self.capacity - self.bytes.len());
        let mut buffer = vec![0; len];
        let read = nix::sys::uio::pread(file, &mut buffer, offset as i64)?;
        self.bytes.extend_from_slice(&buffer[..read]);
        Ok(read)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr {
    pub ino: u64,
    pub size: u64,
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime: u64,
    pub mtime_nanos: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub node: u64,
    pub attr: Attr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub ino: u64,
    pub next_offset: u64,
    pub kind: u32,
    pub name: String,
    /// READDIRPLUS only; `None` for a nodeid of 0.
    pub entry: Option<Entry>,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

fn parse_attr(bytes: &[u8]) -> Attr {
    Attr {
        ino: u64_at(bytes, 0),
        size: u64_at(bytes, 8),
        mtime: u64_at(bytes, 32),
        mtime_nanos: u32_at(bytes, 52),
        mode: u32_at(bytes, 60),
        nlink: u32_at(bytes, 64),
        uid: u32_at(bytes, 68),
        gid: u32_at(bytes, 72),
    }
}

fn parse_entry(bytes: &[u8]) -> Entry {
    assert_eq!(u64_at(bytes, 16), 1, "entry_valid");
    assert_eq!(u64_at(bytes, 24), 1, "attr_valid");
    Entry {
        node: u64_at(bytes, 0),
        attr: parse_attr(&bytes[40..128]),
    }
}

fn with_nul(name: &str) -> Vec<u8> {
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0);
    bytes
}

fn read_in(fh: u64, offset: u64, size: u32) -> Vec<u8> {
    let mut args = Vec::new();
    args.extend_from_slice(&fh.to_le_bytes());
    args.extend_from_slice(&offset.to_le_bytes());
    args.extend_from_slice(&size.to_le_bytes());
    args.extend_from_slice(&[0; 20]);
    args
}

/// The parts of `fuse_setattr_in` a test wants to set.
#[derive(Clone, Copy, Debug, Default)]
pub struct SetAttrIn {
    pub valid: u32,
    pub fh: u64,
    pub size: u64,
    pub atime: u64,
    pub mtime: u64,
    pub atime_nanos: u32,
    pub mtime_nanos: u32,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
}

impl SetAttrIn {
    pub fn encode(&self) -> Vec<u8> {
        let mut args = Vec::new();
        args.extend_from_slice(&self.valid.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&self.fh.to_le_bytes());
        args.extend_from_slice(&self.size.to_le_bytes());
        args.extend_from_slice(&[0; 8]);
        args.extend_from_slice(&self.atime.to_le_bytes());
        args.extend_from_slice(&self.mtime.to_le_bytes());
        args.extend_from_slice(&[0; 8]);
        args.extend_from_slice(&self.atime_nanos.to_le_bytes());
        args.extend_from_slice(&self.mtime_nanos.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&self.mode.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args.extend_from_slice(&self.uid.to_le_bytes());
        args.extend_from_slice(&self.gid.to_le_bytes());
        args.extend_from_slice(&[0; 4]);
        args
    }
}

/// `fuse_in_header` for a request of `len` bytes in all.
pub fn in_header(opcode: u32, unique: u64, node: u64, len: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(40);
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(&opcode.to_le_bytes());
    bytes.extend_from_slice(&unique.to_le_bytes());
    bytes.extend_from_slice(&node.to_le_bytes());
    bytes.extend_from_slice(&[0; 16]);
    bytes
}

fn parse_dirents(mut bytes: &[u8], is_plus: bool) -> Vec<DirEntry> {
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        let mut entry = None;
        if is_plus {
            if u64_at(bytes, 0) != 0 {
                entry = Some(parse_entry(bytes));
            }
            bytes = &bytes[128..];
        }
        let name_len = u32_at(bytes, 16) as usize;
        let record = (24 + name_len).next_multiple_of(8);
        entries.push(DirEntry {
            ino: u64_at(bytes, 0),
            next_offset: u64_at(bytes, 8),
            kind: u32_at(bytes, 20),
            name: String::from_utf8(bytes[24..24 + name_len].to_vec()).expect("utf-8 name"),
            entry,
        });
        bytes = &bytes[record..];
    }
    entries
}

pub fn shares_of(shares: &[(&str, &Path, bool)]) -> Vec<Share> {
    shares
        .iter()
        .map(|(key, path, read_only)| Share {
            key: (*key).to_owned(),
            path: path.to_path_buf(),
            read_only: *read_only,
            conversations: None,
        })
        .collect()
}

/// A temporary folder with a canonical path, as a share requires (`$TMPDIR` goes through a symlink
/// on macOS).
pub struct TempFolder {
    _guard: tempfile::TempDir,
    pub path: PathBuf,
}

impl TempFolder {
    pub fn new() -> Self {
        let guard = tempfile::tempdir().expect("temporary folder");
        let path = fs::canonicalize(guard.path()).expect("canonical path");
        Self {
            _guard: guard,
            path,
        }
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

/// A session with one writable share named `s`, and the share root's node.
pub fn one_share() -> (Fs, TempFolder, u64) {
    let folder = TempFolder::new();
    let fs = Fs::new();
    fs.share(&[("s", &folder.path, false)]);
    let root = fs.lookup(ROOT, "s").expect("share root").node;
    (fs, folder, root)
}

/// Pure names from a listing.
pub fn names(entries: &[DirEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}
