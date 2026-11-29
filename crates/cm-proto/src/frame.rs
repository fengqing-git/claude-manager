//! Wire framing: `u32 big-endian length | u8 tag | payload`, where the length covers the tag
//! and the payload.

use std::io;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

/// Largest allowed tag plus payload.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

const TAG_CONTROL: u8 = 0x01;
const TAG_DATA: u8 = 0x02;
const TAG_STDERR: u8 = 0x03;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// A JSON control message, in both directions.
    Control(Bytes),
    /// Raw bytes: terminal input and output, log lines.
    Data(Bytes),
    /// Standard error of a session without a terminal (daemon to client only).
    Stderr(Bytes),
}

impl Frame {
    pub fn control<T: Serialize + ?Sized>(message: &T) -> Result<Self, serde_json::Error> {
        serde_json::to_vec(message).map(|json| Self::Control(json.into()))
    }

    /// Decodes a control frame; any other frame kind is reported as `None`.
    pub fn decode_control<T: DeserializeOwned>(&self) -> Option<Result<T, serde_json::Error>> {
        match self {
            Self::Control(json) => Some(serde_json::from_slice(json)),
            Self::Data(_) | Self::Stderr(_) => None,
        }
    }

    fn parts(&self) -> (u8, &Bytes) {
        match self {
            Self::Control(payload) => (TAG_CONTROL, payload),
            Self::Data(payload) => (TAG_DATA, payload),
            Self::Stderr(payload) => (TAG_STDERR, payload),
        }
    }
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("connection error")]
    Io(#[from] io::Error),
    #[error("frame of {len} bytes exceeds the {MAX_FRAME_LEN}-byte limit")]
    TooLarge { len: usize },
    #[error("received an empty frame")]
    Empty,
    #[error("received a frame with unknown tag {0:#04x}")]
    UnknownTag(u8),
}

/// Encodes and decodes [`Frame`]s. Oversized frames are rejected on both sides.
#[derive(Debug)]
pub struct FrameCodec {
    lengths: LengthDelimitedCodec,
}

impl FrameCodec {
    pub fn new() -> Self {
        let lengths = LengthDelimitedCodec::builder()
            .big_endian()
            .length_field_type::<u32>()
            .max_frame_length(MAX_FRAME_LEN)
            .new_codec();
        Self { lengths }
    }
}

impl Default for FrameCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder for FrameCodec {
    type Item = Frame;
    type Error = FrameError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Frame>, FrameError> {
        let Some(mut body) = self.lengths.decode(src)? else {
            return Ok(None);
        };
        if body.is_empty() {
            return Err(FrameError::Empty);
        }
        let tag = body.get_u8();
        let payload = body.freeze();
        match tag {
            TAG_CONTROL => Ok(Some(Frame::Control(payload))),
            TAG_DATA => Ok(Some(Frame::Data(payload))),
            TAG_STDERR => Ok(Some(Frame::Stderr(payload))),
            other => Err(FrameError::UnknownTag(other)),
        }
    }
}

impl Encoder<Frame> for FrameCodec {
    type Error = FrameError;

    fn encode(&mut self, frame: Frame, dst: &mut BytesMut) -> Result<(), FrameError> {
        let (tag, payload) = frame.parts();
        let len = payload.len() + 1;
        if len > MAX_FRAME_LEN {
            return Err(FrameError::TooLarge { len });
        }
        dst.reserve(4 + len);
        // Lossless: `len` is at most MAX_FRAME_LEN.
        dst.put_u32(len as u32);
        dst.put_u8(tag);
        dst.extend_from_slice(payload);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use futures::{SinkExt, StreamExt};
    use tokio_util::codec::{FramedRead, FramedWrite};

    use super::*;

    fn encode(frame: Frame) -> BytesMut {
        let mut buffer = BytesMut::new();
        FrameCodec::new().encode(frame, &mut buffer).unwrap();
        buffer
    }

    #[test]
    fn encodes_length_tag_and_payload() {
        let buffer = encode(Frame::Data(Bytes::from_static(b"hi")));
        assert_eq!(&buffer[..], &[0, 0, 0, 3, TAG_DATA, b'h', b'i']);
    }

    #[test]
    fn round_trips_every_frame_kind() {
        let frames = [
            Frame::Control(Bytes::from_static(br#"{"id":1}"#)),
            Frame::Data(Bytes::new()),
            Frame::Stderr(Bytes::from(vec![0xff; 70_000])),
        ];
        let mut codec = FrameCodec::new();
        let mut buffer = BytesMut::new();
        for frame in &frames {
            codec.encode(frame.clone(), &mut buffer).unwrap();
        }
        for frame in frames {
            assert_eq!(codec.decode(&mut buffer).unwrap(), Some(frame));
        }
        assert_eq!(codec.decode(&mut buffer).unwrap(), None);
    }

    #[test]
    fn waits_for_partial_frames() {
        let full = encode(Frame::Data(Bytes::from_static(b"hello")));
        let mut codec = FrameCodec::new();
        let mut buffer = BytesMut::from(&full[..6]);
        assert_eq!(codec.decode(&mut buffer).unwrap(), None);
        buffer.extend_from_slice(&full[6..]);
        assert_eq!(
            codec.decode(&mut buffer).unwrap(),
            Some(Frame::Data(Bytes::from_static(b"hello")))
        );
    }

    #[test]
    fn accepts_the_largest_frame_and_rejects_anything_bigger() {
        let largest = Frame::Data(Bytes::from(vec![7; MAX_FRAME_LEN - 1]));
        let mut buffer = encode(largest.clone());
        assert_eq!(
            FrameCodec::new().decode(&mut buffer).unwrap(),
            Some(largest)
        );

        let too_big = Frame::Data(Bytes::from(vec![7; MAX_FRAME_LEN]));
        let error = FrameCodec::new()
            .encode(too_big, &mut BytesMut::new())
            .unwrap_err();
        assert!(matches!(error, FrameError::TooLarge { .. }));

        let mut header = BytesMut::new();
        header.put_u32(MAX_FRAME_LEN as u32 + 1);
        header.put_u8(TAG_DATA);
        assert!(matches!(
            FrameCodec::new().decode(&mut header),
            Err(FrameError::Io(_))
        ));
    }

    #[test]
    fn rejects_empty_and_unknown_frames() {
        let mut empty = BytesMut::from(&[0u8, 0, 0, 0][..]);
        assert!(matches!(
            FrameCodec::new().decode(&mut empty),
            Err(FrameError::Empty)
        ));
        let mut unknown = BytesMut::from(&[0u8, 0, 0, 1, 0x09][..]);
        assert!(matches!(
            FrameCodec::new().decode(&mut unknown),
            Err(FrameError::UnknownTag(0x09))
        ));
    }

    #[tokio::test]
    async fn frames_survive_a_byte_stream() {
        let (client, server) = tokio::io::duplex(64);
        let mut writer = FramedWrite::new(client, FrameCodec::new());
        let mut reader = FramedRead::new(server, FrameCodec::new());
        let sent = Frame::control(&serde_json::json!({"hello": {"protocol": 1}})).unwrap();
        let expected = sent.clone();
        tokio::spawn(async move { writer.send(sent).await.unwrap() });
        let received = reader.next().await.unwrap().unwrap();
        assert_eq!(received, expected);
        let value: serde_json::Value = received.decode_control().unwrap().unwrap();
        assert_eq!(value["hello"]["protocol"], 1);
    }
}
