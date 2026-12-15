//! Framing: `u32 big-endian length | u8 tag | payload`, where the length covers the tag and the
//! payload, as on the daemon's socket.

use std::io;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use thiserror::Error;
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

/// Largest allowed tag plus payload.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// What a frame carries. The payload of each is a JSON object ([`crate::message`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Tag {
    /// The plugin's hello, and the daemon's answer to it.
    Hello = 1,
    /// A call of the plugin: a daemon method or a host service.
    Call = 2,
    /// The daemon's answer to a call or a subscription.
    Result = 3,
    /// The plugin asks for events.
    Subscribe = 4,
    /// A subscription ends: the plugin drops it, or the daemon ends it.
    Unsubscribe = 5,
    /// An event of a subscription.
    Event = 6,
    /// The daemon calls one of the plugin's exports.
    Invoke = 7,
    /// The plugin's answer to an invoke.
    Reply = 8,
    /// A line for the plugin's log.
    Log = 9,
}

/// Tags kept for extensions that both ends agree on in the hello and its welcome.
pub const EXTENSION_TAGS: std::ops::RangeInclusive<u8> = 0x40..=0x4f;

impl Tag {
    pub const ALL: [Tag; 9] = [
        Tag::Hello,
        Tag::Call,
        Tag::Result,
        Tag::Subscribe,
        Tag::Unsubscribe,
        Tag::Event,
        Tag::Invoke,
        Tag::Reply,
        Tag::Log,
    ];

    pub fn from_u8(value: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|tag| *tag as u8 == value)
    }
}

/// One frame as it comes off the pipe; [`crate::FromPlugin`] and [`crate::FromDaemon`] read
/// what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub tag: u8,
    pub payload: Bytes,
}

impl Frame {
    pub fn new(tag: Tag, payload: impl Into<Bytes>) -> Self {
        Self {
            tag: tag as u8,
            payload: payload.into(),
        }
    }
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("the channel failed")]
    Io(#[from] io::Error),
    #[error("a frame of {len} bytes is over the {MAX_FRAME_LEN}-byte limit")]
    TooLarge { len: usize },
    #[error("an empty frame")]
    Empty,
}

/// Encodes and decodes [`Frame`]s. Frames over [`MAX_FRAME_LEN`] are refused both ways.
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
        Ok(Some(Frame {
            tag,
            payload: body.freeze(),
        }))
    }
}

impl Encoder<Frame> for FrameCodec {
    type Error = FrameError;

    fn encode(&mut self, frame: Frame, dst: &mut BytesMut) -> Result<(), FrameError> {
        let len = frame.payload.len() + 1;
        if len > MAX_FRAME_LEN {
            return Err(FrameError::TooLarge { len });
        }
        dst.reserve(4 + len);
        // Lossless: `len` is at most MAX_FRAME_LEN.
        dst.put_u32(len as u32);
        dst.put_u8(frame.tag);
        dst.extend_from_slice(&frame.payload);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn encode(frame: Frame) -> BytesMut {
        let mut buffer = BytesMut::new();
        FrameCodec::new().encode(frame, &mut buffer).unwrap();
        buffer
    }

    #[test]
    fn a_frame_is_its_length_tag_and_payload() {
        let buffer = encode(Frame::new(Tag::Call, &b"{}"[..]));
        assert_eq!(&buffer[..], &[0, 0, 0, 3, 2, b'{', b'}']);
    }

    #[test]
    fn frames_come_back_as_they_went_and_wait_for_their_last_byte() {
        let mut codec = FrameCodec::new();
        let mut buffer = BytesMut::new();
        let frames = [
            Frame::new(Tag::Hello, &b"{\"protocol\":1}"[..]),
            Frame::new(Tag::Log, Bytes::new()),
            Frame {
                tag: 0x41,
                payload: Bytes::from(vec![7; 70_000]),
            },
        ];
        for frame in &frames {
            codec.encode(frame.clone(), &mut buffer).unwrap();
        }
        let mut partial = buffer.split_to(5);
        assert_eq!(codec.decode(&mut partial).unwrap(), None);
        partial.unsplit(buffer);
        for frame in frames {
            assert_eq!(codec.decode(&mut partial).unwrap(), Some(frame));
        }
        assert_eq!(codec.decode(&mut partial).unwrap(), None);
    }

    #[test]
    fn frames_over_the_limit_are_refused_both_ways() {
        let largest = Frame::new(Tag::Result, vec![b' '; MAX_FRAME_LEN - 1]);
        let mut buffer = encode(largest.clone());
        assert_eq!(
            FrameCodec::new().decode(&mut buffer).unwrap(),
            Some(largest)
        );

        let too_big = Frame::new(Tag::Result, vec![b' '; MAX_FRAME_LEN]);
        let error = FrameCodec::new()
            .encode(too_big, &mut BytesMut::new())
            .unwrap_err();
        assert!(matches!(error, FrameError::TooLarge { .. }));

        let mut header = BytesMut::new();
        header.put_u32(MAX_FRAME_LEN as u32 + 1);
        header.put_u8(Tag::Result as u8);
        assert!(matches!(
            FrameCodec::new().decode(&mut header),
            Err(FrameError::Io(_))
        ));
    }

    #[test]
    fn an_empty_frame_is_refused() {
        let mut empty = BytesMut::from(&[0u8, 0, 0, 0][..]);
        assert!(matches!(
            FrameCodec::new().decode(&mut empty),
            Err(FrameError::Empty)
        ));
    }

    #[test]
    fn tags_have_their_numbers() {
        let numbers: Vec<u8> = Tag::ALL.iter().map(|tag| *tag as u8).collect();
        assert_eq!(numbers, (1..=9).collect::<Vec<u8>>());
        for tag in Tag::ALL {
            assert_eq!(Tag::from_u8(tag as u8), Some(tag));
        }
        assert_eq!(Tag::from_u8(0), None);
        assert_eq!(Tag::from_u8(10), None);
        assert_eq!(Tag::from_u8(0x40), None);
    }
}
