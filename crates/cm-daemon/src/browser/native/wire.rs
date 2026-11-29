use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use cm_platform::browser_process::{receive_with_fds, register_browser_socket, send_with_fds};
use serde::{Deserialize, Serialize};
use tokio::io::unix::AsyncFd;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) v: u8,
    pub(super) id: u32,
    pub(super) op: String,
    pub(super) argv: Option<Vec<String>>,
    pub(super) env: Option<Vec<String>>,
    pub(super) fd_map: Option<Vec<i32>>,
    pub(super) cwd: Option<String>,
    pub(super) new_process_group: Option<bool>,
    pub(super) disclaim_responsibility: Option<bool>,
    pub(super) cpu_mitigations: Option<bool>,
    pub(super) pid: Option<u32>,
    pub(super) token: Option<String>,
    pub(super) signal: Option<i32>,
}

pub(super) struct Channel(AsyncFd<UnixStream>);

impl Channel {
    pub(super) fn new(socket: UnixStream) -> io::Result<Self> {
        Ok(Self(register_browser_socket(socket)?))
    }

    pub(super) async fn receive(&self) -> io::Result<(Request, Vec<OwnedFd>)> {
        let mut header = [0; 4];
        let descriptors = self.exact(&mut header, true).await?;
        let size = u32::from_be_bytes(header) as usize;
        if size == 0 || size > 65536 {
            return Err(invalid());
        }
        let mut bytes = vec![0; size];
        self.exact(&mut bytes, false).await?;
        let request = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        Ok((request, descriptors))
    }

    async fn exact(&self, mut buffer: &mut [u8], rights: bool) -> io::Result<Vec<OwnedFd>> {
        let mut descriptors = Vec::new();
        let mut first = true;
        while !buffer.is_empty() {
            let mut ready = self.0.readable().await?;
            let result = ready.try_io(|socket| receive_with_fds(socket.get_ref().as_fd(), buffer));
            let Ok(result) = result else { continue };
            let (size, received) = result?;
            if size == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            if !received.is_empty() && (!rights || !first) {
                return Err(invalid());
            }
            descriptors.extend(received);
            buffer = &mut buffer[size..];
            first = false;
        }
        Ok(descriptors)
    }

    pub(super) async fn send(&self, response: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(response).map_err(io::Error::other)?;
        if bytes.is_empty() || bytes.len() > 65536 {
            return Err(invalid());
        }
        let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
        frame.extend(bytes);
        let mut remaining = frame.as_slice();
        while !remaining.is_empty() {
            let mut ready = self.0.writable().await?;
            let result =
                ready.try_io(|socket| send_with_fds(socket.get_ref().as_fd(), remaining, &[]));
            let Ok(result) = result else { continue };
            let size = result?;
            if size == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            remaining = &remaining[size..];
        }
        Ok(())
    }
}

pub(super) fn invalid() -> io::Error {
    io::Error::other("invalid browser process channel")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_platform::browser_process::send_with_fds;
    use std::io::Write;

    #[tokio::test]
    async fn receives_private_descriptor_only_with_the_first_header_bytes() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let (descriptor, _peer) = UnixStream::pair().unwrap();
        let channel = Channel::new(server).unwrap();
        let payload = br#"{"v":1,"id":1,"op":"spawn"}"#;
        let header = (payload.len() as u32).to_be_bytes();
        send_with_fds(client.as_fd(), &header[..2], &[descriptor.as_fd()]).unwrap();
        client.write_all(&header[2..]).unwrap();
        client.write_all(payload).unwrap();
        let (request, descriptors) = channel.receive().await.unwrap();
        assert_eq!(request.id, 1);
        assert_eq!(descriptors.len(), 1);
    }

    #[tokio::test]
    async fn rejects_rights_in_payload_and_oversized_frames() {
        let (mut client, server) = UnixStream::pair().unwrap();
        let (descriptor, _peer) = UnixStream::pair().unwrap();
        let channel = Channel::new(server).unwrap();
        client.write_all(&2u32.to_be_bytes()).unwrap();
        send_with_fds(client.as_fd(), b"{}", &[descriptor.as_fd()]).unwrap();
        assert!(channel.receive().await.is_err());
        let (mut client, server) = UnixStream::pair().unwrap();
        let channel = Channel::new(server).unwrap();
        client.write_all(&65537u32.to_be_bytes()).unwrap();
        assert!(channel.receive().await.is_err());
    }
}
