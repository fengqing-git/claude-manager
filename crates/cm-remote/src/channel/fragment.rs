//! Splitting messages into frames and joining them again.
//!
//! A frame's plaintext starts with its type: `0x00 | message` carries a whole message,
//! `0x01 | total: u32 | chunk` starts a longer one and `0x02 | chunk` continues it until `total`
//! bytes have arrived. One long message is joined at a time; whole messages may come in between,
//! which is how a ping passes a long transfer.

use std::collections::VecDeque;

use zeroize::Zeroizing;

use super::ChannelError;
use crate::codec::{Reader, Writer};
use crate::error::FormatError;

/// The longest message a channel carries, header included.
pub const MAX_MESSAGE_LEN: usize = 8 * 1024 * 1024;
/// What a long message's buffer starts at; it doubles as the frames arrive.
const FIRST_RESERVE: usize = 64 * 1024;

const WHOLE: u8 = 0x00;
const START: u8 = 0x01;
const CONTINUE: u8 = 0x02;
const START_OVERHEAD: usize = 5;
pub(crate) const MIN_FRAME_LEN: usize = START_OVERHEAD + 1;

/// Messages waiting to be sent. Control messages go first and are always whole; application
/// messages go in the order they were queued, each one finished before the next starts.
#[derive(Default)]
pub(crate) struct Outbox {
    control: VecDeque<Zeroizing<Vec<u8>>>,
    messages: VecDeque<Zeroizing<Vec<u8>>>,
    sent: usize,
    queued: usize,
}

impl Outbox {
    pub(crate) fn push_control(&mut self, message: Zeroizing<Vec<u8>>) {
        self.control.push_back(message);
    }

    pub(crate) fn push(&mut self, message: Zeroizing<Vec<u8>>) {
        self.queued += message.len();
        self.messages.push_back(message);
    }

    pub(crate) fn control_len(&self) -> usize {
        self.control.len()
    }

    /// Bytes of application messages not yet handed out in frames.
    pub(crate) fn queued_bytes(&self) -> usize {
        self.queued - self.sent
    }

    /// The plaintext of the next frame, at most `frame_limit` bytes (at least
    /// [`MIN_FRAME_LEN`]). Application messages wait while `may_send_messages` is false.
    pub(crate) fn next_frame(
        &mut self,
        may_send_messages: bool,
        frame_limit: usize,
    ) -> Option<Zeroizing<Vec<u8>>> {
        let frame_limit = frame_limit.max(MIN_FRAME_LEN);
        if let Some(control) = self.control.pop_front() {
            return Some(frame(WHOLE, None, &control));
        }
        if !may_send_messages {
            return None;
        }
        let message = self.messages.front()?;
        let (frame, chunk_len) = if self.sent == 0 && message.len() < frame_limit {
            (frame(WHOLE, None, message), message.len())
        } else if self.sent == 0 {
            let chunk = &message[..frame_limit - START_OVERHEAD];
            // Lossless: queued messages are at most MAX_MESSAGE_LEN long.
            let total = message.len() as u32;
            (frame(START, Some(total), chunk), chunk.len())
        } else {
            let end = message.len().min(self.sent + frame_limit - 1);
            let chunk = &message[self.sent..end];
            (frame(CONTINUE, None, chunk), chunk.len())
        };
        self.sent += chunk_len;
        if self.sent == message.len() {
            self.queued -= message.len();
            self.sent = 0;
            self.messages.pop_front();
        }
        Some(frame)
    }
}

pub(crate) fn is_whole(frame: &[u8]) -> bool {
    frame.first() == Some(&WHOLE)
}

fn frame(kind: u8, total: Option<u32>, chunk: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut writer = Writer::with_capacity(START_OVERHEAD + chunk.len());
    writer.u8(kind);
    if let Some(total) = total {
        writer.u32(total);
    }
    writer.bytes(chunk);
    writer.into_bytes()
}

/// Joins the frames of one direction back into messages, none longer than its limit.
pub(crate) struct Reassembler {
    partial: Option<Zeroizing<Vec<u8>>>,
    total: usize,
    limit: usize,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new(MAX_MESSAGE_LEN)
    }
}

impl Reassembler {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            partial: None,
            total: 0,
            limit: limit.min(MAX_MESSAGE_LEN),
        }
    }

    /// Applies to messages that start from now on.
    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit.min(MAX_MESSAGE_LEN);
    }

    /// Returns a message once its last frame arrived.
    pub(crate) fn push(
        &mut self,
        frame: &[u8],
    ) -> Result<Option<Zeroizing<Vec<u8>>>, ChannelError> {
        let mut reader = Reader::new(frame);
        match reader.u8()? {
            WHOLE => {
                let message = reader.rest();
                if message.len() > self.limit {
                    return Err(FormatError::TooLong {
                        what: "a message",
                        limit: self.limit,
                        actual: message.len(),
                    }
                    .into());
                }
                Ok(Some(Zeroizing::new(message.to_vec())))
            }
            START => {
                if self.partial.is_some() {
                    return Err(ChannelError::Protocol(
                        "a long message started before the previous one ended",
                    ));
                }
                let total = usize::try_from(reader.u32()?).unwrap_or(usize::MAX);
                let chunk = reader.rest();
                if total > self.limit {
                    return Err(FormatError::TooLong {
                        what: "a message",
                        limit: self.limit,
                        actual: total,
                    }
                    .into());
                }
                if chunk.is_empty() || chunk.len() >= total {
                    return Err(ChannelError::Protocol(
                        "a long message's first frame was empty or held all of it",
                    ));
                }
                // Only what has come is reserved: a peer that names a large total and sends
                // little ties up little.
                let mut buffer = Zeroizing::new(Vec::with_capacity(
                    total.min(FIRST_RESERVE.max(chunk.len())),
                ));
                buffer.extend_from_slice(chunk);
                self.partial = Some(buffer);
                self.total = total;
                Ok(None)
            }
            CONTINUE => {
                let Some(buffer) = self.partial.as_mut() else {
                    return Err(ChannelError::Protocol(
                        "a continuation arrived with no long message started",
                    ));
                };
                let chunk = reader.rest();
                if chunk.is_empty() || chunk.len() > self.total - buffer.len() {
                    return Err(ChannelError::Protocol(
                        "a continuation was empty or ran past its message",
                    ));
                }
                extend_wiped(buffer, chunk, self.total);
                if buffer.len() < self.total {
                    return Ok(None);
                }
                Ok(self.partial.take())
            }
            other => Err(FormatError::UnknownTag(other).into()),
        }
    }
}

/// Appends `chunk`, moving to a larger buffer when it must: never by reallocating in place, which
/// would leave the old bytes behind unwiped. The old buffer is wiped as it is dropped.
fn extend_wiped(buffer: &mut Zeroizing<Vec<u8>>, chunk: &[u8], total: usize) {
    let needed = buffer.len() + chunk.len();
    if needed > buffer.capacity() {
        let capacity = needed.max(buffer.capacity().saturating_mul(2)).min(total);
        let mut larger = Zeroizing::new(Vec::with_capacity(capacity));
        larger.extend_from_slice(buffer);
        *buffer = larger;
    }
    buffer.extend_from_slice(chunk);
}

#[cfg(test)]
#[path = "fragment_tests.rs"]
mod tests;
