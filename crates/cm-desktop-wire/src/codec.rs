use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{MAX_HEADER_LEN, MAX_PAYLOAD_LEN};

const PREFIX_LEN: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("a message header of {0} bytes is over the limit")]
    HeaderTooLong(usize),
    #[error("a message payload of {0} bytes is over the limit")]
    PayloadTooLong(usize),
    #[error("a message header is not valid JSON for this protocol")]
    Header(#[source] serde_json::Error),
    #[error("could not encode a message header")]
    Encode(#[source] serde_json::Error),
    #[error("invalid message: {0}")]
    Invalid(&'static str),
}

/// One message as bytes on the wire.
pub fn encode<T: Serialize>(header: &T, payload: &[u8]) -> Result<Vec<u8>, WireError> {
    let mut bytes = encode_header_with(header, payload.len(), payload.len())?;
    bytes.extend_from_slice(payload);
    Ok(bytes)
}

/// The bytes of a message up to its payload, for a sender that writes the `payload_len`
/// bytes of payload itself right after: together they are what [`encode`] returns.
pub fn encode_header<T: Serialize>(header: &T, payload_len: usize) -> Result<Vec<u8>, WireError> {
    encode_header_with(header, payload_len, 0)
}

fn encode_header_with<T: Serialize>(
    header: &T,
    payload_len: usize,
    room: usize,
) -> Result<Vec<u8>, WireError> {
    let json = serde_json::to_vec(header).map_err(WireError::Encode)?;
    if json.len() > MAX_HEADER_LEN {
        return Err(WireError::HeaderTooLong(json.len()));
    }
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(WireError::PayloadTooLong(payload_len));
    }
    let mut bytes = Vec::with_capacity(PREFIX_LEN + json.len() + room);
    bytes.extend_from_slice(&length(json.len()).to_le_bytes());
    bytes.extend_from_slice(&length(payload_len).to_le_bytes());
    bytes.extend_from_slice(&json);
    Ok(bytes)
}

fn length(len: usize) -> u32 {
    u32::try_from(len).expect("lengths are checked against limits far below u32::MAX")
}

/// Splits a byte stream back into messages. Any error is final: the stream is out of step
/// and the connection must close.
#[derive(Debug, Default)]
pub struct Decoder {
    buffer: Vec<u8>,
    /// Where the next message starts; consumed bytes are dropped once they dominate.
    start: usize,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 && self.start >= self.buffer.len() / 2 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole message, its header decoded as `T`.
    #[allow(
        clippy::should_implement_trait,
        reason = "fallible and generic over the header type, unlike Iterator::next"
    )]
    pub fn next<T: DeserializeOwned>(&mut self) -> Result<Option<(T, Vec<u8>)>, WireError> {
        let pending = &self.buffer[self.start..];
        if pending.len() < PREFIX_LEN {
            return Ok(None);
        }
        let header_len = read_u32(&pending[0..4]);
        let payload_len = read_u32(&pending[4..8]);
        if header_len > MAX_HEADER_LEN {
            return Err(WireError::HeaderTooLong(header_len));
        }
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(WireError::PayloadTooLong(payload_len));
        }
        let total = PREFIX_LEN + header_len + payload_len;
        if pending.len() < total {
            let missing = total - pending.len();
            self.buffer.reserve(missing);
            return Ok(None);
        }
        let header = serde_json::from_slice(&pending[PREFIX_LEN..PREFIX_LEN + header_len])
            .map_err(WireError::Header)?;
        let payload = pending[PREFIX_LEN + header_len..total].to_vec();
        self.start += total;
        if self.start == self.buffer.len() {
            self.buffer.clear();
            self.start = 0;
        }
        Ok(Some((header, payload)))
    }
}

fn read_u32(bytes: &[u8]) -> usize {
    let mut word = [0; 4];
    word.copy_from_slice(bytes);
    u32::from_le_bytes(word) as usize
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{ToGuest, ToHost};

    #[test]
    fn round_trips_a_message_split_at_every_byte() {
        let message = ToGuest::Commit {
            text: "你好".to_owned(),
            time: Some(1016.0),
        };
        let bytes = encode(&message, b"").unwrap();
        let mut decoder = Decoder::new();
        for byte in &bytes[..bytes.len() - 1] {
            decoder.push(std::slice::from_ref(byte));
            assert!(decoder.next::<ToGuest>().unwrap().is_none());
        }
        decoder.push(&bytes[bytes.len() - 1..]);
        let (back, payload) = decoder.next::<ToGuest>().unwrap().unwrap();
        assert_eq!(back, message);
        assert!(payload.is_empty());
    }

    #[test]
    fn keeps_the_payload_with_its_header() {
        let mut decoder = Decoder::new();
        decoder.push(&encode(&ToHost::Closed { id: 1 }, b"").unwrap());
        decoder.push(&encode(&ToHost::Closed { id: 2 }, b"abc").unwrap());
        let (first, first_payload) = decoder.next::<ToHost>().unwrap().unwrap();
        let (second, second_payload) = decoder.next::<ToHost>().unwrap().unwrap();
        assert_eq!(first, ToHost::Closed { id: 1 });
        assert!(first_payload.is_empty());
        assert_eq!(second, ToHost::Closed { id: 2 });
        assert_eq!(second_payload, b"abc");
        assert!(decoder.next::<ToHost>().unwrap().is_none());
    }

    #[test]
    fn a_header_and_its_payload_written_apart_are_the_whole_message() {
        let message = ToHost::Closed { id: 7 };
        let mut bytes = encode_header(&message, 5).unwrap();
        bytes.extend_from_slice(b"hello");
        assert_eq!(bytes, encode(&message, b"hello").unwrap());
        assert!(matches!(
            encode_header(&message, crate::MAX_PAYLOAD_LEN + 1),
            Err(WireError::PayloadTooLong(_))
        ));
    }

    #[test]
    fn refuses_an_oversized_header_before_buffering_it() {
        let mut decoder = Decoder::new();
        let mut prefix = Vec::new();
        prefix.extend_from_slice(&(u32::MAX).to_le_bytes());
        prefix.extend_from_slice(&0u32.to_le_bytes());
        decoder.push(&prefix);
        assert!(matches!(
            decoder.next::<ToHost>(),
            Err(WireError::HeaderTooLong(_))
        ));
    }

    #[test]
    fn refuses_an_unknown_message_type() {
        let mut decoder = Decoder::new();
        decoder.push(&encode(&serde_json::json!({"type": "format_disk"}), b"").unwrap());
        assert!(matches!(
            decoder.next::<ToHost>(),
            Err(WireError::Header(_))
        ));
    }

    proptest! {
        #[test]
        fn never_panics_on_arbitrary_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let mut decoder = Decoder::new();
            decoder.push(&bytes);
            while let Ok(Some(_)) = decoder.next::<ToHost>() {}
        }
    }
}
