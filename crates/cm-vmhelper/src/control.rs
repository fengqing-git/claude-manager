//! The helper's end of the control socket. Blocking: one thread reads, writes are serialized.

use std::io::{self, IoSlice, Read, Write};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Mutex;

use cm_vmhelper::protocol::{self, DaemonMessage, FrameDecoder, HelperMessage};
use nix::sys::socket::{ControlMessage, MsgFlags, sendmsg};

/// Sends messages to the daemon. Clones of the socket share one write lock.
pub(crate) struct Writer {
    stream: Mutex<UnixStream>,
}

impl Writer {
    pub(crate) fn new(stream: UnixStream) -> Self {
        Self {
            stream: Mutex::new(stream),
        }
    }

    pub(crate) fn send(&self, message: &HelperMessage) -> io::Result<()> {
        let frame = protocol::encode(message).map_err(io::Error::other)?;
        self.stream
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .write_all(&frame)
    }

    /// The descriptors must stay open here until the daemon has them: XNU can tear down a
    /// socket in flight once its sender closes it (see docs/vm.md).
    pub(crate) fn send_with_descriptors(
        &self,
        message: &HelperMessage,
        descriptors: &[BorrowedFd<'_>],
    ) -> io::Result<()> {
        let frame = protocol::encode(message).map_err(io::Error::other)?;
        let raw: Vec<_> = descriptors.iter().map(AsRawFd::as_raw_fd).collect();
        let stream = self
            .stream
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let control = [ControlMessage::ScmRights(&raw)];
        let sent = sendmsg::<()>(
            stream.as_raw_fd(),
            &[IoSlice::new(&frame)],
            &control,
            MsgFlags::empty(),
            None,
        )?;
        // The descriptors went with the first byte; the rest of the frame is plain.
        (&*stream).write_all(&frame[sent..])
    }
}

pub(crate) struct Reader {
    stream: UnixStream,
    decoder: FrameDecoder,
}

impl Reader {
    pub(crate) fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            decoder: FrameDecoder::default(),
        }
    }

    /// The next message, or `None` at end of stream. A damaged stream is an error, which the
    /// caller treats as the daemon being gone.
    pub(crate) fn next_message(&mut self) -> io::Result<Option<DaemonMessage>> {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            if let Some(frame) = self.decoder.next_frame().map_err(io::Error::other)? {
                return protocol::decode(&frame).map(Some).map_err(io::Error::other);
            }
            let count = self.stream.read(&mut buffer)?;
            if count == 0 {
                return Ok(None);
            }
            self.decoder.push(&buffer[..count]);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;

    #[test]
    fn frames_reach_the_other_end_with_their_descriptors() {
        let (near, far) = UnixStream::pair().unwrap();
        let (kept, _peer) = UnixStream::pair().unwrap();
        let writer = Writer::new(near);
        writer
            .send_with_descriptors(&HelperMessage::Configured, &[kept.as_fd()])
            .unwrap();
        let mut bytes = [0u8; 64];
        let mut received = Vec::new();
        let mut space = nix::cmsg_space!([std::os::fd::RawFd; 4]);
        let mut iov = [io::IoSliceMut::new(&mut bytes)];
        let message = nix::sys::socket::recvmsg::<()>(
            far.as_raw_fd(),
            &mut iov,
            Some(&mut space),
            MsgFlags::empty(),
        )
        .unwrap();
        for control in message.cmsgs().unwrap() {
            if let nix::sys::socket::ControlMessageOwned::ScmRights(fds) = control {
                received.extend(fds);
            }
        }
        assert_eq!(received.len(), 1);
        for fd in received {
            nix::unistd::close(fd).unwrap();
        }
    }

    #[test]
    fn reader_returns_none_at_end_of_stream_and_rejects_garbage() {
        let (near, far) = UnixStream::pair().unwrap();
        let mut reader = Reader::new(far);
        drop(near);
        assert!(reader.next_message().unwrap().is_none());

        let (mut near, far) = UnixStream::pair().unwrap();
        let mut reader = Reader::new(far);
        near.write_all(&5u32.to_be_bytes()).unwrap();
        near.write_all(b"hello").unwrap();
        assert!(reader.next_message().is_err());
    }
}
