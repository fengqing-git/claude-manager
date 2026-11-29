use super::fragment::MIN_FRAME_LEN;
use super::message::MAX_CONTROL_LEN;
use crate::error::Error;
use crate::pairing::{GRANT_OVERHEAD, MAX_PAIRING_PAYLOAD_LEN, REPLY_LEN, REQUEST_OVERHEAD};
use crate::session::{REQUEST_LEN, TAG_LEN};
use crate::wire::{MAX_PAYLOAD_LEN, PREFIX_LEN, SESSION_ID_LEN};

/// What a session frame's payload holds besides the frame's plaintext.
pub(crate) const FRAME_OVERHEAD: usize = PREFIX_LEN + SESSION_ID_LEN + TAG_LEN;

// What this crate sends whole: the handshakes, and a frame with the longest control message.
const LONGEST_PAIRING: usize = PREFIX_LEN + REQUEST_OVERHEAD + MAX_PAIRING_PAYLOAD_LEN;
const LONGEST_CONTROL_FRAME: usize = FRAME_OVERHEAD + 1 + MAX_CONTROL_LEN;
const _: () = assert!(LONGEST_PAIRING >= PREFIX_LEN + GRANT_OVERHEAD + MAX_PAIRING_PAYLOAD_LEN);
const _: () = assert!(LONGEST_PAIRING >= PREFIX_LEN + REPLY_LEN);
const _: () = assert!(LONGEST_PAIRING >= PREFIX_LEN + SESSION_ID_LEN + REQUEST_LEN);
const _: () = assert!(LONGEST_PAIRING >= LONGEST_CONTROL_FRAME);
const _: () = assert!(MAX_CONTROL_LEN + 1 >= MIN_FRAME_LEN);

/// The most bytes a relay payload may hold. The relay announces it in its hello; a
/// [`Channel`](crate::Channel) never hands out a longer payload than its limit, whatever the
/// headers this crate adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadLimit(usize);

impl PayloadLimit {
    /// What the relay documents: 65 536 bytes.
    pub const DEFAULT: Self = Self(65_536);
    /// The smallest limit this crate works with, so that what it cannot split fits: the longest
    /// pairing request, and every control message of a channel in one frame.
    pub const MIN: usize = LONGEST_PAIRING;

    /// Takes the maximum payload the relay's hello announces, unchanged: this crate subtracts the
    /// headers it adds itself. A limit above [`MAX_PAYLOAD_LEN`], what one encrypted frame fills,
    /// counts as that.
    pub fn new(max_payload_len: usize) -> Result<Self, Error> {
        if max_payload_len < Self::MIN {
            return Err(Error::PayloadLimit {
                minimum: Self::MIN,
                actual: max_payload_len,
            });
        }
        Ok(Self(max_payload_len.min(MAX_PAYLOAD_LEN)))
    }

    /// The longest payload a channel hands out under this limit.
    pub fn max_payload_len(self) -> usize {
        self.0
    }

    /// The longest plaintext of one frame, fragment header included.
    pub(crate) fn frame_len(self) -> usize {
        self.0 - FRAME_OVERHEAD
    }
}

impl Default for PayloadLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
#[path = "limit_tests.rs"]
mod tests;
