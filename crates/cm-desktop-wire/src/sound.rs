//! Linux's sound: 48 kHz, stereo, interleaved signed 16-bit little-endian samples, as the
//! payload of [`crate::ToHost::Sound`]. A frame is one sample of each channel.

use crate::WireError;

/// Frames a second.
pub const SOUND_RATE: u32 = 48_000;
/// Bytes of one frame.
pub const SOUND_FRAME_BYTES: usize = 4;
/// The most sound one message carries: 100 ms.
pub const MAX_SOUND_BYTES: usize = SOUND_RATE as usize / 10 * SOUND_FRAME_BYTES;
/// The longest a computer may say sound takes to be heard there, in milliseconds.
pub const MAX_SOUND_DELAY_MS: u32 = 2_000;
/// The largest position: a JSON number both sides read exactly.
const MAX_POSITION: u64 = (1 << 53) - 1;

pub(crate) fn check_sound(position: u64, payload_len: usize) -> Result<(), WireError> {
    if payload_len == 0 || payload_len > MAX_SOUND_BYTES {
        return Err(WireError::Invalid("sound length out of range"));
    }
    if !payload_len.is_multiple_of(SOUND_FRAME_BYTES) {
        return Err(WireError::Invalid("sound not of whole frames"));
    }
    if position > MAX_POSITION - MAX_SOUND_BYTES as u64 {
        return Err(WireError::Invalid("sound position out of range"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
