//! Our own pipelined SFTP v3 client. Every request carries an id, so callers may have any
//! number in flight on one session; bulk transfers keep dozens outstanding.

pub(crate) mod bulk;
pub(crate) mod codec;
mod session;
mod status;
#[cfg(test)]
mod tests;
mod transport;

use std::sync::Arc;

use bytes::{Bytes, BytesMut};

use crate::connection::Connection;
use crate::error::Error;

use self::codec::{Reply, Request};
pub(crate) use self::session::Limits;
use self::session::{Pending, Session};
use self::status::unexpected;
pub(crate) use self::status::{expect_ok, is_not_found, read_reply};

/// Pipelined READDIR requests per directory.
const READDIR_DEPTH: usize = 4;
const MAX_DIR_ENTRIES: usize = 1_000_000;

/// File attributes as SFTP v3 carries them; absent fields are `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileAttributes {
    pub size: Option<u64>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub permissions: Option<u32>,
    pub atime: Option<u32>,
    pub mtime: Option<u32>,
}

impl FileAttributes {
    pub fn is_dir(&self) -> bool {
        self.file_type() == Some(0o040000)
    }

    pub fn is_file(&self) -> bool {
        self.file_type() == Some(0o100000)
    }

    pub fn is_symlink(&self) -> bool {
        self.file_type() == Some(0o120000)
    }

    fn file_type(&self) -> Option<u32> {
        self.permissions.map(|mode| mode & 0o170000)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub attributes: FileAttributes,
}

/// One SFTP session (its own channel). Cheap to clone; requests from clones are pipelined.
#[derive(Clone)]
pub struct Sftp {
    session: Arc<Session>,
}

impl std::fmt::Debug for Sftp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Sftp")
            .field("extensions", &self.session.extensions)
            .finish()
    }
}

/// An open remote file.
#[derive(Debug, Clone)]
pub(crate) struct RemoteFile {
    pub(crate) handle: Bytes,
}

impl Sftp {
    pub(crate) async fn start(connection: &Connection) -> Result<Self, Error> {
        Ok(Self {
            session: Session::start(connection).await?,
        })
    }

    pub async fn stat(&self, path: &str) -> Result<FileAttributes, Error> {
        self.attributes(codec::STAT, path).await
    }

    /// Like [`Self::stat`] but describes a symbolic link itself.
    pub async fn lstat(&self, path: &str) -> Result<FileAttributes, Error> {
        self.attributes(codec::LSTAT, path).await
    }

    /// `None` when nothing exists at `path`.
    pub(crate) async fn stat_if_exists(&self, path: &str) -> Result<Option<FileAttributes>, Error> {
        match self.stat(path).await {
            Ok(attributes) => Ok(Some(attributes)),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn realpath(&self, path: &str) -> Result<String, Error> {
        let reply = self.path_request(codec::REALPATH, path).await?;
        match reply {
            Reply::Name(mut entries) if entries.len() == 1 => Ok(entries.remove(0).name),
            other => Err(unexpected(other, path)),
        }
    }

    /// The entries of a directory, without `.` and `..`.
    pub async fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>, Error> {
        let handle = match self.path_request(codec::OPENDIR, path).await? {
            Reply::Handle(handle) => handle,
            other => return Err(unexpected(other, path)),
        };
        let listing = self.read_dir_handle(&handle, path).await;
        // Nothing depends on the close: send it and move on (one round trip less).
        let _ = self.session.send(|id| {
            Request::new(codec::CLOSE, id, 4 + handle.len())
                .string(&handle)
                .finish()
        });
        listing
    }

    async fn read_dir_handle(&self, handle: &Bytes, path: &str) -> Result<Vec<DirEntry>, Error> {
        let mut entries = Vec::new();
        let mut inflight = std::collections::VecDeque::new();
        let mut is_done = false;
        loop {
            while !is_done && inflight.len() < READDIR_DEPTH {
                inflight.push_back(self.session.send(|id| {
                    Request::new(codec::READDIR, id, 4 + handle.len())
                        .string(handle)
                        .finish()
                })?);
            }
            let Some(pending) = inflight.pop_front() else {
                break;
            };
            match pending.await? {
                Reply::Name(batch) => {
                    entries.extend(
                        batch
                            .into_iter()
                            .filter(|entry| entry.name != "." && entry.name != ".."),
                    );
                    if entries.len() > MAX_DIR_ENTRIES {
                        return Err(Error::invalid_data("the directory has too many entries"));
                    }
                }
                Reply::Status {
                    code: codec::FX_EOF,
                    ..
                } => is_done = true,
                other => return Err(unexpected(other, path)),
            }
        }
        Ok(entries)
    }

    pub async fn mkdir(&self, path: &str, mode: Option<u32>) -> Result<(), Error> {
        let attributes = FileAttributes {
            permissions: mode,
            ..FileAttributes::default()
        };
        let reply = self
            .session
            .call(|id| {
                Request::new(codec::MKDIR, id, path.len() + 16)
                    .string(path.as_bytes())
                    .attributes(&attributes)
                    .finish()
            })
            .await?;
        expect_ok(reply, path)
    }

    pub async fn rmdir(&self, path: &str) -> Result<(), Error> {
        expect_ok(self.path_request(codec::RMDIR, path).await?, path)
    }

    pub async fn remove(&self, path: &str) -> Result<(), Error> {
        expect_ok(self.path_request(codec::REMOVE, path).await?, path)
    }

    /// Renames `from` to `to`, replacing `to` when the server supports
    /// `posix-rename@openssh.com` (otherwise an existing `to` is removed first).
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        self.rename_pending(from, to)?.await
    }

    /// Queues the rename now; the returned future waits for the reply.
    pub(crate) fn rename_pending(
        &self,
        from: &str,
        to: &str,
    ) -> Result<impl Future<Output = Result<(), Error>> + use<>, Error> {
        let (from, to) = (from.to_owned(), to.to_owned());
        let sftp = self.clone();
        let pending = if self.session.extensions.posix_rename {
            Some(self.session.send(|id| {
                Request::new(codec::EXTENDED, id, 32 + from.len() + to.len())
                    .string(b"posix-rename@openssh.com")
                    .string(from.as_bytes())
                    .string(to.as_bytes())
                    .finish()
            })?)
        } else {
            None
        };
        Ok(async move {
            if let Some(pending) = pending {
                return expect_ok(pending.await?, &to);
            }
            match sftp.plain_rename(&from, &to).await {
                Err(Error::Remote { .. }) => {
                    // RENAME refuses to replace; this fallback is not atomic.
                    let _ = sftp.remove(&to).await;
                    sftp.plain_rename(&from, &to).await
                }
                other => other,
            }
        })
    }

    async fn plain_rename(&self, from: &str, to: &str) -> Result<(), Error> {
        let reply = self
            .session
            .call(|id| {
                Request::new(codec::RENAME, id, 8 + from.len() + to.len())
                    .string(from.as_bytes())
                    .string(to.as_bytes())
                    .finish()
            })
            .await?;
        expect_ok(reply, to)
    }

    pub async fn setstat(&self, path: &str, attributes: &FileAttributes) -> Result<(), Error> {
        self.setstat_pending(path, attributes)?.await
    }

    pub(crate) fn setstat_pending(
        &self,
        path: &str,
        attributes: &FileAttributes,
    ) -> Result<impl Future<Output = Result<(), Error>> + use<>, Error> {
        let pending = self.session.send(|id| {
            Request::new(codec::SETSTAT, id, path.len() + 32)
                .string(path.as_bytes())
                .attributes(attributes)
                .finish()
        })?;
        let path = path.to_owned();
        Ok(async move { expect_ok(pending.await?, &path) })
    }

    /// The whole file, refusing files larger than `max` bytes.
    pub async fn read_file(&self, path: &str, max: usize) -> Result<Vec<u8>, Error> {
        let file = self
            .open(path, codec::OPEN_READ, &FileAttributes::default())
            .await?;
        let result = async {
            let limits = self.limits().await;
            let mut data = Vec::new();
            loop {
                let offset = data.len() as u64;
                match self.read(&file, offset, limits.read).await? {
                    Some(chunk) => {
                        if data.len() + chunk.len() > max {
                            return Err(Error::invalid_data(format!(
                                "{path} is larger than {max} bytes"
                            )));
                        }
                        data.extend_from_slice(&chunk);
                    }
                    None => return Ok(data),
                }
            }
        }
        .await;
        let closed = self.close(&file).await;
        let data = result?;
        closed?;
        Ok(data)
    }

    /// Creates or replaces the file with `data`.
    pub async fn write_file(&self, path: &str, data: Bytes) -> Result<(), Error> {
        let flags = codec::OPEN_WRITE | codec::OPEN_CREATE | codec::OPEN_TRUNCATE;
        let file = self.open(path, flags, &FileAttributes::default()).await?;
        let limits = self.limits().await;
        let mut inflight = Vec::new();
        let mut offset = 0;
        for chunk in data.chunks(limits.write as usize) {
            let mut packet = BytesMut::zeroed(codec::write_header_len(&file.handle));
            packet.extend_from_slice(chunk);
            inflight.push(self.write_prepared(&file, offset, packet)?);
            offset += chunk.len() as u64;
        }
        let mut result = Ok(());
        for pending in inflight {
            if let Err(error) = expect_ok(pending.await?, path) {
                result = Err(error);
            }
        }
        let closed = self.close(&file).await;
        result?;
        closed
    }

    pub(crate) async fn limits(&self) -> Limits {
        self.session.limits().await
    }

    pub(crate) async fn open(
        &self,
        path: &str,
        flags: u32,
        attributes: &FileAttributes,
    ) -> Result<RemoteFile, Error> {
        let reply = self
            .session
            .call(|id| {
                Request::new(codec::OPEN, id, path.len() + 32)
                    .string(path.as_bytes())
                    .u32(flags)
                    .attributes(attributes)
                    .finish()
            })
            .await?;
        match reply {
            Reply::Handle(handle) => Ok(RemoteFile { handle }),
            other => Err(unexpected(other, path)),
        }
    }

    pub(crate) async fn close(&self, file: &RemoteFile) -> Result<(), Error> {
        self.close_handle(&file.handle).await
    }

    async fn close_handle(&self, handle: &Bytes) -> Result<(), Error> {
        let reply = self
            .session
            .call(|id| {
                Request::new(codec::CLOSE, id, 4 + handle.len())
                    .string(handle)
                    .finish()
            })
            .await?;
        expect_ok(reply, "the remote file")
    }

    /// `None` at end of file. A reply may be shorter than asked.
    pub(crate) async fn read(
        &self,
        file: &RemoteFile,
        offset: u64,
        length: u32,
    ) -> Result<Option<Bytes>, Error> {
        read_reply(self.read_pending(file, offset, length)?.await?, length)
    }

    pub(crate) fn read_pending(
        &self,
        file: &RemoteFile,
        offset: u64,
        length: u32,
    ) -> Result<Pending, Error> {
        self.session.send(|id| {
            Request::new(codec::READ, id, 16 + file.handle.len())
                .string(&file.handle)
                .u64(offset)
                .u32(length)
                .finish()
        })
    }

    /// Sends a WRITE whose payload follows [`codec::write_header_len`] reserved bytes.
    pub(crate) fn write_prepared(
        &self,
        file: &RemoteFile,
        offset: u64,
        packet: BytesMut,
    ) -> Result<Pending, Error> {
        self.session
            .send(|id| codec::finish_write(packet, id, &file.handle, offset))
    }

    async fn attributes(&self, kind: u8, path: &str) -> Result<FileAttributes, Error> {
        match self.path_request(kind, path).await? {
            Reply::Attributes(attributes) => Ok(attributes),
            other => Err(unexpected(other, path)),
        }
    }

    async fn path_request(&self, kind: u8, path: &str) -> Result<Reply, Error> {
        self.session
            .call(|id| {
                Request::new(kind, id, 4 + path.len())
                    .string(path.as_bytes())
                    .finish()
            })
            .await
    }
}
