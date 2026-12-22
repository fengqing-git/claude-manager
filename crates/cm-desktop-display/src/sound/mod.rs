//! The sound server of the apps the session runs: they find it as `PULSE_SERVER` and speak
//! PulseAudio's own protocol to it. It has one speaker and no microphone. What the apps play is
//! mixed to 48 kHz stereo and paced by the clock, whether or not anybody listens, so a page's
//! video always goes on.
//!
//! All but `serve` is pure (bytes and times in, bytes out). Whatever an app sends is bounded: one
//! that breaks the rules loses its own connection and nothing else.

mod clock;
mod device;
mod mix;
mod packet;
pub(crate) mod serve;
mod server;
mod stream;

#[cfg(test)]
mod testing;

/// Frames mixed at once: 20 ms.
const BLOCK_FRAMES: usize = 960;
const CHANNELS: usize = 2;
