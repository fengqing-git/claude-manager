//! A minimal SFTP v3 client over an in-memory stream; each test binary uses part of it.
#![allow(dead_code)]
use cm_guest_bridge::sftp::{self, SharedRoots};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

pub struct Client {
    io: DuplexStream,
    id: u32,
}
pub fn string(bytes: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}
pub fn fields(values: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        string(value, &mut out);
    }
    out
}
pub fn status(bytes: &[u8]) -> u32 {
    assert_eq!(bytes[0], 101);
    u32::from_be_bytes(bytes[5..9].try_into().unwrap())
}
impl Client {
    pub async fn new(roots: Arc<SharedRoots>) -> Self {
        let (client, server) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let _ = sftp::serve(server, roots).await;
        });
        let mut this = Self { io: client, id: 0 };
        this.send(&[1, 0, 0, 0, 3]).await;
        assert_eq!(this.receive().await[0], 2);
        this
    }
    pub async fn send(&mut self, bytes: &[u8]) {
        self.io.write_u32(bytes.len() as u32).await.unwrap();
        self.io.write_all(bytes).await.unwrap();
    }
    pub async fn receive(&mut self) -> Vec<u8> {
        let size = self.io.read_u32().await.unwrap();
        assert!(size <= 128 * 1024);
        let mut bytes = vec![0; size as usize];
        self.io.read_exact(&mut bytes).await.unwrap();
        bytes
    }
    pub async fn call(&mut self, kind: u8, data: Vec<u8>) -> Vec<u8> {
        self.id += 1;
        let mut packet = vec![kind];
        packet.extend_from_slice(&self.id.to_be_bytes());
        packet.extend(data);
        self.send(&packet).await;
        self.receive().await
    }
    pub async fn open(&mut self, path: &str, flags: u32) -> Vec<u8> {
        let mut data = fields(&[path.as_bytes()]);
        data.extend_from_slice(&flags.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        let result = self.call(3, data).await;
        assert_eq!(result[0], 102, "open failed: {result:?}");
        result[9..].to_vec()
    }
    pub async fn write(&mut self, handle: &[u8], data: &[u8]) -> u32 {
        let mut packet = fields(&[handle]);
        packet.extend_from_slice(&0u64.to_be_bytes());
        string(data, &mut packet);
        status(&self.call(6, packet).await)
    }
    pub async fn read(&mut self, handle: &[u8]) -> Vec<u8> {
        let mut packet = fields(&[handle]);
        packet.extend_from_slice(&0u64.to_be_bytes());
        packet.extend_from_slice(&32_768u32.to_be_bytes());
        self.call(5, packet).await
    }
    /// The status of a request whose only field is `path`; 0 for a reply that is not a status.
    pub async fn on_path(&mut self, kind: u8, path: &str) -> u32 {
        outcome(&self.call(kind, fields(&[path.as_bytes()])).await)
    }
    pub async fn mkdir(&mut self, path: &str) -> u32 {
        let mut data = fields(&[path.as_bytes()]);
        data.extend_from_slice(&0u32.to_be_bytes());
        outcome(&self.call(14, data).await)
    }
    pub async fn setstat(&mut self, path: &str) -> u32 {
        let mut data = fields(&[path.as_bytes()]);
        data.extend_from_slice(&4u32.to_be_bytes());
        data.extend_from_slice(&0o644u32.to_be_bytes());
        outcome(&self.call(9, data).await)
    }
    pub async fn try_open(&mut self, path: &str, flags: u32) -> u32 {
        let mut data = fields(&[path.as_bytes()]);
        data.extend_from_slice(&flags.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        outcome(&self.call(3, data).await)
    }
    pub async fn rename(&mut self, old: &str, new: &str) -> u32 {
        outcome(
            &self
                .call(18, fields(&[old.as_bytes(), new.as_bytes()]))
                .await,
        )
    }
    pub async fn posix_rename(&mut self, old: &str, new: &str) -> u32 {
        let data = fields(&[b"posix-rename@openssh.com", old.as_bytes(), new.as_bytes()]);
        outcome(&self.call(200, data).await)
    }
    pub async fn symlink(&mut self, link: &str, target: &str) -> u32 {
        outcome(
            &self
                .call(20, fields(&[link.as_bytes(), target.as_bytes()]))
                .await,
        )
    }
    /// The names a folder lists, or the status that refused opening it.
    pub async fn list(&mut self, path: &str) -> Result<Vec<String>, u32> {
        let reply = self.call(11, fields(&[path.as_bytes()])).await;
        if reply[0] != 102 {
            return Err(status(&reply));
        }
        let handle = reply[9..].to_vec();
        let mut names = Vec::new();
        loop {
            let reply = self.call(12, fields(&[&handle])).await;
            if reply[0] == 101 {
                assert_eq!(status(&reply), 1, "listing failed");
                break;
            }
            assert_eq!(reply[0], 104);
            let count = u32::from_be_bytes(reply[5..9].try_into().unwrap());
            let mut at = 9;
            for _ in 0..count {
                let (name, next) = take_string(&reply, at);
                let (_, next) = take_string(&reply, next);
                at = skip_attrs(&reply, next);
                names.push(String::from_utf8(name).unwrap());
            }
        }
        assert_eq!(status(&self.call(4, fields(&[&handle])).await), 0);
        names.sort();
        Ok(names)
    }
}
fn outcome(reply: &[u8]) -> u32 {
    if reply[0] == 101 { status(reply) } else { 0 }
}
fn take_string(bytes: &[u8], at: usize) -> (Vec<u8>, usize) {
    let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (bytes[at + 4..at + 4 + size].to_vec(), at + 4 + size)
}
fn skip_attrs(bytes: &[u8], mut at: usize) -> usize {
    let flags = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    at += 4;
    for (bit, size) in [(1, 8), (2, 8), (4, 4), (8, 8)] {
        if flags & bit != 0 {
            at += size;
        }
    }
    at
}
