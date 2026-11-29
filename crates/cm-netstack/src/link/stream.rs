//! Frames prefixed by a 4-byte big-endian length, as used by QEMU stream netdevs.

use std::io;

use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite, ReadHalf, WriteHalf};
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

use super::{Frame, FrameLink, FrameSink, FrameSource, max_frame_len};

impl FrameLink {
    /// A length-out-of-range frame ends the link instead of being skipped,
    /// because a peer that sends one has lost framing.
    pub fn length_prefixed<S>(io: S, mtu: u16) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let codec = || {
            LengthDelimitedCodec::builder()
                .length_field_length(4)
                .big_endian()
                .max_frame_length(max_frame_len(mtu))
                .new_codec()
        };
        let (read, write) = tokio::io::split(io);
        Self {
            source: Box::new(StreamSource(FramedRead::new(read, codec()))),
            sink: Box::new(StreamSink(FramedWrite::new(write, codec()))),
            mtu,
        }
    }
}

struct StreamSource<S>(FramedRead<ReadHalf<S>, LengthDelimitedCodec>);

#[async_trait]
impl<S> FrameSource for StreamSource<S>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    async fn recv(&mut self) -> io::Result<Frame> {
        match self.0.next().await {
            Some(frame) => Ok(frame?.freeze()),
            None => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "frame stream closed",
            )),
        }
    }
}

struct StreamSink<S>(FramedWrite<WriteHalf<S>, LengthDelimitedCodec>);

#[async_trait]
impl<S> FrameSink for StreamSink<S>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    async fn send(&mut self, frame: Frame) -> io::Result<()> {
        self.0.send(frame).await
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[tokio::test]
    async fn frames_carry_a_big_endian_length_prefix() {
        let (ours, mut peer) = duplex(8192);
        let mut link = FrameLink::length_prefixed(ours, 1500);

        link.sink
            .send(Bytes::from_static(b"abc"))
            .await
            .expect("send");
        let mut wire = [0u8; 7];
        peer.read_exact(&mut wire).await.expect("read");
        assert_eq!(&wire, b"\x00\x00\x00\x03abc");

        peer.write_all(b"\x00\x00\x00\x02hi").await.expect("write");
        let frame = link.source.recv().await.expect("frame");
        assert_eq!(frame.as_ref(), b"hi");
    }

    #[tokio::test]
    async fn an_oversized_length_ends_the_link() {
        let (ours, mut peer) = duplex(8192);
        let mut link = FrameLink::length_prefixed(ours, 1500);
        peer.write_all(&(1515u32).to_be_bytes())
            .await
            .expect("write");
        assert!(link.source.recv().await.is_err());
    }

    #[tokio::test]
    async fn eof_ends_the_link() {
        let (ours, peer) = duplex(8192);
        let mut link = FrameLink::length_prefixed(ours, 1500);
        drop(peer);
        let error = link.source.recv().await.expect_err("closed");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }
}
