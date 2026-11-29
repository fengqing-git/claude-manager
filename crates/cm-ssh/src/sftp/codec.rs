//! SFTP v3 packets (draft-ietf-secsh-filexfer-02): encoding requests, decoding replies.
//! Every length from the server is checked against what is left of its packet.

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::error::Error;
use crate::sftp::{DirEntry, FileAttributes};

pub(crate) const INIT: u8 = 1;
pub(crate) const VERSION: u8 = 2;
pub(crate) const OPEN: u8 = 3;
pub(crate) const CLOSE: u8 = 4;
pub(crate) const READ: u8 = 5;
pub(crate) const WRITE: u8 = 6;
pub(crate) const LSTAT: u8 = 7;
pub(crate) const SETSTAT: u8 = 9;
pub(crate) const OPENDIR: u8 = 11;
pub(crate) const READDIR: u8 = 12;
pub(crate) const REMOVE: u8 = 13;
pub(crate) const MKDIR: u8 = 14;
pub(crate) const RMDIR: u8 = 15;
pub(crate) const REALPATH: u8 = 16;
pub(crate) const STAT: u8 = 17;
pub(crate) const RENAME: u8 = 18;
pub(crate) const STATUS: u8 = 101;
pub(crate) const HANDLE: u8 = 102;
pub(crate) const DATA: u8 = 103;
pub(crate) const NAME: u8 = 104;
pub(crate) const ATTRS: u8 = 105;
pub(crate) const EXTENDED: u8 = 200;
pub(crate) const EXTENDED_REPLY: u8 = 201;

pub(crate) const FX_OK: u32 = 0;
pub(crate) const FX_EOF: u32 = 1;
pub(crate) const FX_NO_SUCH_FILE: u32 = 2;
pub(crate) const FX_PERMISSION_DENIED: u32 = 3;
pub(crate) const FX_OP_UNSUPPORTED: u32 = 8;

pub(crate) const OPEN_READ: u32 = 0x01;
pub(crate) const OPEN_WRITE: u32 = 0x02;
pub(crate) const OPEN_CREATE: u32 = 0x08;
pub(crate) const OPEN_TRUNCATE: u32 = 0x10;

const ATTR_SIZE: u32 = 0x01;
const ATTR_UIDGID: u32 = 0x02;
const ATTR_PERMISSIONS: u32 = 0x04;
const ATTR_ACMODTIME: u32 = 0x08;
const ATTR_EXTENDED: u32 = 0x8000_0000;

/// Largest reply we accept: a 1 MiB read plus headers, or a large directory listing.
pub(crate) const MAX_FRAME: usize = 4 * 1024 * 1024;
/// Server text (status messages, names) we keep at most.
const MAX_TEXT: usize = 4096;
const MAX_EXTENDED_ATTRIBUTES: u32 = 64;

/// Bytes before the payload of a WRITE: length, type, id, handle, offset, data length.
pub(crate) fn write_header_len(handle: &[u8]) -> usize {
    4 + 1 + 4 + 4 + handle.len() + 8 + 4
}

/// A request under construction: length placeholder, type, id.
pub(crate) struct Request(BytesMut);

impl Request {
    pub(crate) fn new(kind: u8, id: u32, capacity: usize) -> Self {
        let mut buffer = BytesMut::with_capacity(9 + capacity);
        buffer.put_u32(0);
        buffer.put_u8(kind);
        buffer.put_u32(id);
        Self(buffer)
    }

    /// INIT has no request id.
    pub(crate) fn init() -> Bytes {
        let mut buffer = BytesMut::with_capacity(9);
        buffer.put_u32(5);
        buffer.put_u8(INIT);
        buffer.put_u32(3);
        buffer.freeze()
    }

    pub(crate) fn string(mut self, value: &[u8]) -> Self {
        // Our own strings are paths and handles, far below 4 GiB.
        self.0.put_u32(value.len() as u32);
        self.0.put_slice(value);
        self
    }

    pub(crate) fn u32(mut self, value: u32) -> Self {
        self.0.put_u32(value);
        self
    }

    pub(crate) fn u64(mut self, value: u64) -> Self {
        self.0.put_u64(value);
        self
    }

    pub(crate) fn attributes(mut self, attributes: &FileAttributes) -> Self {
        encode_attributes(&mut self.0, attributes);
        self
    }

    pub(crate) fn finish(mut self) -> Bytes {
        let length = (self.0.len() - 4) as u32;
        self.0[..4].copy_from_slice(&length.to_be_bytes());
        self.0.freeze()
    }
}

/// Fills in the header of a WRITE whose payload already sits after
/// [`write_header_len`] reserved bytes, so file data is never copied again.
pub(crate) fn finish_write(mut packet: BytesMut, id: u32, handle: &[u8], offset: u64) -> Bytes {
    let header = write_header_len(handle);
    let data_len = (packet.len() - header) as u32;
    let mut head = &mut packet[..header];
    head.put_u32((packet_len_after_length(header, data_len)) as u32);
    head.put_u8(WRITE);
    head.put_u32(id);
    head.put_u32(handle.len() as u32);
    head.put_slice(handle);
    head.put_u64(offset);
    head.put_u32(data_len);
    packet.freeze()
}

fn packet_len_after_length(header: usize, data_len: u32) -> usize {
    header - 4 + data_len as usize
}

fn encode_attributes(buffer: &mut BytesMut, attributes: &FileAttributes) {
    let mut flags = 0;
    if attributes.size.is_some() {
        flags |= ATTR_SIZE;
    }
    if attributes.uid.is_some() && attributes.gid.is_some() {
        flags |= ATTR_UIDGID;
    }
    if attributes.permissions.is_some() {
        flags |= ATTR_PERMISSIONS;
    }
    if attributes.atime.is_some() || attributes.mtime.is_some() {
        flags |= ATTR_ACMODTIME;
    }
    buffer.put_u32(flags);
    if let Some(size) = attributes.size {
        buffer.put_u64(size);
    }
    if let (Some(uid), Some(gid)) = (attributes.uid, attributes.gid) {
        buffer.put_u32(uid);
        buffer.put_u32(gid);
    }
    if let Some(permissions) = attributes.permissions {
        buffer.put_u32(permissions);
    }
    if attributes.atime.is_some() || attributes.mtime.is_some() {
        let mtime = attributes.mtime.or(attributes.atime).unwrap_or(0);
        buffer.put_u32(attributes.atime.unwrap_or(mtime));
        buffer.put_u32(mtime);
    }
}

/// A decoded reply.
#[derive(Debug)]
pub(crate) enum Reply {
    Status { code: u32, message: String },
    Handle(Bytes),
    Data(Bytes),
    Name(Vec<DirEntry>),
    Attributes(FileAttributes),
    Extended(Bytes),
}

/// Takes one complete packet off the front of `buffer`, if there is one.
pub(crate) fn take_frame(buffer: &mut BytesMut) -> Result<Option<Bytes>, Error> {
    if buffer.len() < 4 {
        return Ok(None);
    }
    let length = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(Error::invalid_data(format!(
            "SFTP packet of {length} bytes is out of bounds"
        )));
    }
    if buffer.len() < 4 + length {
        buffer.reserve(4 + length - buffer.len());
        return Ok(None);
    }
    buffer.advance(4);
    Ok(Some(buffer.split_to(length).freeze()))
}

/// The packet type and, for everything but VERSION, the request id.
pub(crate) fn split_header(frame: &mut Bytes) -> Result<(u8, u32), Error> {
    let mut cursor = Cursor(frame);
    let kind = cursor.u8()?;
    let id = cursor.u32()?;
    Ok((kind, id))
}

pub(crate) fn decode_reply(kind: u8, mut body: Bytes) -> Result<Reply, Error> {
    let mut cursor = Cursor(&mut body);
    let reply = match kind {
        STATUS => {
            let code = cursor.u32()?;
            // Old servers omit the message.
            let message = if cursor.remaining() >= 4 {
                cursor.text()?
            } else {
                String::new()
            };
            Reply::Status { code, message }
        }
        HANDLE => Reply::Handle(cursor.bytes(256)?),
        DATA => {
            let data = cursor.bytes(MAX_FRAME)?;
            Reply::Data(data)
        }
        NAME => {
            let count = cursor.u32()? as usize;
            // Each entry needs at least two empty strings and a flags word.
            if count > cursor.remaining() / 12 {
                return Err(Error::invalid_data("SFTP name count exceeds the packet"));
            }
            let mut entries = Vec::with_capacity(count);
            for _ in 0..count {
                let name = cursor.text()?;
                cursor.skip_string()?;
                let attributes = cursor.attributes()?;
                entries.push(DirEntry { name, attributes });
            }
            Reply::Name(entries)
        }
        ATTRS => Reply::Attributes(cursor.attributes()?),
        EXTENDED_REPLY => Reply::Extended(cursor.rest()),
        other => {
            return Err(Error::invalid_data(format!(
                "unexpected SFTP reply type {other}"
            )));
        }
    };
    Ok(reply)
}

/// The extension pairs after VERSION's version number.
pub(crate) fn decode_extensions(mut body: Bytes) -> Result<Vec<(String, String)>, Error> {
    let mut cursor = Cursor(&mut body);
    let mut extensions = Vec::new();
    while cursor.remaining() > 0 && extensions.len() < 64 {
        let name = cursor.text()?;
        let data = cursor.text()?;
        extensions.push((name, data));
    }
    Ok(extensions)
}

/// `limits@openssh.com`: max packet, read and write lengths, open handles.
pub(crate) fn decode_limits(mut body: Bytes) -> Result<[u64; 4], Error> {
    let mut cursor = Cursor(&mut body);
    Ok([cursor.u64()?, cursor.u64()?, cursor.u64()?, cursor.u64()?])
}

struct Cursor<'a>(&'a mut Bytes);

impl Cursor<'_> {
    fn remaining(&self) -> usize {
        self.0.len()
    }

    fn need(&self, count: usize) -> Result<(), Error> {
        if self.0.len() < count {
            return Err(Error::invalid_data("truncated SFTP packet"));
        }
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, Error> {
        self.need(1)?;
        Ok(self.0.get_u8())
    }

    fn u32(&mut self) -> Result<u32, Error> {
        self.need(4)?;
        Ok(self.0.get_u32())
    }

    fn u64(&mut self) -> Result<u64, Error> {
        self.need(8)?;
        Ok(self.0.get_u64())
    }

    fn bytes(&mut self, limit: usize) -> Result<Bytes, Error> {
        let length = self.u32()? as usize;
        if length > limit {
            return Err(Error::invalid_data("SFTP string exceeds its limit"));
        }
        self.need(length)?;
        Ok(self.0.split_to(length))
    }

    fn skip_string(&mut self) -> Result<(), Error> {
        let length = self.u32()? as usize;
        self.need(length)?;
        self.0.advance(length);
        Ok(())
    }

    fn text(&mut self) -> Result<String, Error> {
        let bytes = self.bytes(MAX_FRAME)?;
        if bytes.len() > MAX_TEXT {
            return Err(Error::invalid_data("SFTP text is too long"));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn rest(&mut self) -> Bytes {
        self.0.split_off(0)
    }

    fn attributes(&mut self) -> Result<FileAttributes, Error> {
        let flags = self.u32()?;
        let mut attributes = FileAttributes::default();
        if flags & ATTR_SIZE != 0 {
            attributes.size = Some(self.u64()?);
        }
        if flags & ATTR_UIDGID != 0 {
            attributes.uid = Some(self.u32()?);
            attributes.gid = Some(self.u32()?);
        }
        if flags & ATTR_PERMISSIONS != 0 {
            attributes.permissions = Some(self.u32()?);
        }
        if flags & ATTR_ACMODTIME != 0 {
            attributes.atime = Some(self.u32()?);
            attributes.mtime = Some(self.u32()?);
        }
        if flags & ATTR_EXTENDED != 0 {
            let count = self.u32()?;
            if count > MAX_EXTENDED_ATTRIBUTES {
                return Err(Error::invalid_data("too many SFTP extended attributes"));
            }
            for _ in 0..count {
                self.skip_string()?;
                self.skip_string()?;
            }
        }
        Ok(attributes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8]) -> BytesMut {
        let mut buffer = BytesMut::new();
        buffer.put_u32(bytes.len() as u32);
        buffer.put_slice(bytes);
        buffer
    }

    #[test]
    fn waits_for_a_whole_frame_and_takes_exactly_one() {
        let mut buffer = frame(&[STATUS, 0, 0, 0, 7, 0, 0, 0, 0]);
        buffer.put_slice(&[0, 0]);
        let mut whole = take_frame(&mut buffer).unwrap().unwrap();
        assert_eq!(buffer.len(), 2);
        assert!(take_frame(&mut buffer).unwrap().is_none());
        let (kind, id) = split_header(&mut whole).unwrap();
        assert_eq!((kind, id), (STATUS, 7));
        let reply = decode_reply(kind, whole).unwrap();
        assert!(matches!(reply, Reply::Status { code: 0, ref message } if message.is_empty()));
    }

    #[test]
    fn refuses_frames_beyond_the_limit_before_allocating() {
        let mut buffer = BytesMut::new();
        buffer.put_u32(u32::MAX);
        assert!(take_frame(&mut buffer).is_err());
        let mut buffer = BytesMut::new();
        buffer.put_u32(0);
        assert!(take_frame(&mut buffer).is_err());
    }

    #[test]
    fn refuses_strings_longer_than_their_packet() {
        let mut body = BytesMut::new();
        body.put_u32(1_000_000);
        body.put_slice(b"short");
        assert!(decode_reply(DATA, body.freeze()).is_err());
    }

    #[test]
    fn refuses_name_counts_the_packet_cannot_hold() {
        let mut body = BytesMut::new();
        body.put_u32(u32::MAX);
        assert!(decode_reply(NAME, body.freeze()).is_err());
    }

    #[test]
    fn refuses_too_many_extended_attributes() {
        let mut body = BytesMut::new();
        body.put_u32(ATTR_EXTENDED);
        body.put_u32(1_000_000);
        assert!(decode_reply(ATTRS, body.freeze()).is_err());
    }

    #[test]
    fn attributes_round_trip() {
        let attributes = FileAttributes {
            size: Some(42),
            uid: Some(1),
            gid: Some(2),
            permissions: Some(0o100644),
            atime: Some(10),
            mtime: Some(20),
        };
        let mut buffer = BytesMut::new();
        encode_attributes(&mut buffer, &attributes);
        let decoded = decode_reply(ATTRS, buffer.freeze()).unwrap();
        assert!(matches!(decoded, Reply::Attributes(ref value) if *value == attributes));
    }

    #[test]
    fn decodes_names() {
        let mut body = BytesMut::new();
        body.put_u32(1);
        body.put_u32(3);
        body.put_slice(b"a.c");
        body.put_u32(0);
        body.put_u32(ATTR_SIZE);
        body.put_u64(9);
        let Reply::Name(entries) = decode_reply(NAME, body.freeze()).unwrap() else {
            panic!("not a name reply");
        };
        assert_eq!(entries[0].name, "a.c");
        assert_eq!(entries[0].attributes.size, Some(9));
    }

    #[test]
    fn write_header_is_filled_in_place() {
        let handle = b"h1";
        let header = write_header_len(handle);
        let mut packet = BytesMut::zeroed(header);
        packet.put_slice(b"data");
        let packet = finish_write(packet, 5, handle, 1024);
        let mut buffer = BytesMut::from(&packet[..]);
        let mut body = take_frame(&mut buffer).unwrap().unwrap();
        assert_eq!(split_header(&mut body).unwrap(), (WRITE, 5));
        assert_eq!(&body[..6], &[0, 0, 0, 2, b'h', b'1']);
        assert_eq!(&body[body.len() - 4..], b"data");
    }
}
