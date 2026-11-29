//! Reads and writes vhost-user messages on the connection.

use std::io::{self, IoSliceMut, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::sys::socket::{ControlMessageOwned, MsgFlags, recvmsg};

use super::message::{HEADER_SIZE, Header, MAX_REGIONS, ProtocolError, encode_reply};

pub(super) struct Message {
    pub(super) header: Header,
    pub(super) payload: Vec<u8>,
    pub(super) fds: Vec<OwnedFd>,
}

/// The next message, or `None` when the frontend has disconnected between messages.
pub(super) fn read_message(socket: &UnixStream) -> io::Result<Option<Message>> {
    let mut fds = Vec::new();
    let mut header_bytes = [0u8; HEADER_SIZE];
    let received = receive_fully(socket, &mut header_bytes, &mut fds)?;
    if received == 0 {
        return Ok(None);
    }
    if received < HEADER_SIZE {
        return Err(ProtocolError::TruncatedMessage.into());
    }
    let header = Header::parse(header_bytes)?;
    let mut payload = vec![0u8; header.size as usize];
    if receive_fully(socket, &mut payload, &mut fds)? < payload.len() {
        return Err(ProtocolError::TruncatedMessage.into());
    }
    Ok(Some(Message {
        header,
        payload,
        fds,
    }))
}

/// Sends a reply. A frontend that went away reads as a clean disconnect at the next read.
pub(super) fn send_reply(socket: &UnixStream, request: u32, payload: &[u8]) -> io::Result<()> {
    let mut writer = socket;
    match writer.write_all(&encode_reply(request, payload)) {
        Err(error) if is_disconnect(&error) => Ok(()),
        result => result,
    }
}

fn is_disconnect(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
    )
}

/// Fills `buffer` unless the stream ends first, and returns how many bytes arrived. Descriptors
/// normally arrive with the first byte, but they are collected from every read.
fn receive_fully(
    socket: &UnixStream,
    buffer: &mut [u8],
    fds: &mut Vec<OwnedFd>,
) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match receive_some(socket, &mut buffer[filled..], fds) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if is_disconnect(&error) => break,
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

fn receive_some(
    socket: &UnixStream,
    buffer: &mut [u8],
    fds: &mut Vec<OwnedFd>,
) -> io::Result<usize> {
    let mut control = nix::cmsg_space!([RawFd; MAX_REGIONS]);
    let mut slices = [IoSliceMut::new(buffer)];
    let message = recvmsg::<()>(
        socket.as_raw_fd(),
        &mut slices,
        Some(&mut control),
        MsgFlags::empty(),
    )?;
    let count = message.bytes;
    let is_truncated = message.flags.contains(MsgFlags::MSG_CTRUNC);
    for control_message in message.cmsgs()? {
        if let ControlMessageOwned::ScmRights(raw_fds) = control_message {
            for raw in raw_fds {
                fds.push(adopt_received(raw)?);
            }
        }
    }
    if is_truncated || fds.len() > MAX_REGIONS {
        return Err(ProtocolError::TooManyDescriptors.into());
    }
    Ok(count)
}

/// Takes ownership of a descriptor from SCM_RIGHTS. It is inheritable until this runs, because
/// macOS has no MSG_CMSG_CLOEXEC; child processes must be started as docs/conventions.md says.
#[allow(unsafe_code)]
fn adopt_received(raw: RawFd) -> Result<OwnedFd, Errno> {
    // SAFETY: the kernel installed `raw` in this process for this message and nothing else knows
    // about it, so this is its only owner.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    fcntl(&fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    Ok(fd)
}
