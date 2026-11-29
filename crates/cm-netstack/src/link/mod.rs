//! Transports that carry Ethernet frames between a guest NIC and its link runner.

#[cfg(unix)]
mod datagram;
#[cfg(any(test, feature = "test-util"))]
mod memory;
mod pump;
mod stream;

use std::fmt;
use std::io;

use async_trait::async_trait;

pub(crate) use self::pump::{Pumps, spawn_pumps};

/// One Ethernet II frame without FCS.
pub type Frame = bytes::Bytes;

#[async_trait]
pub trait FrameSource: Send + 'static {
    /// Next frame from the guest. An error ends the link.
    async fn recv(&mut self) -> io::Result<Frame>;
}

#[async_trait]
pub trait FrameSink: Send + 'static {
    /// Sends one frame to the guest; awaiting is how backpressure reaches the gateway.
    async fn send(&mut self, frame: Frame) -> io::Result<()>;

    /// Cumulative count of transient send retries, for statistics.
    fn retries(&self) -> u64 {
        0
    }
}

/// Both directions of one guest NIC.
pub struct FrameLink {
    pub source: Box<dyn FrameSource>,
    pub sink: Box<dyn FrameSink>,
    /// IP MTU; frames are at most `mtu + 14` bytes.
    pub mtu: u16,
}

impl fmt::Debug for FrameLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameLink")
            .field("mtu", &self.mtu)
            .finish_non_exhaustive()
    }
}

pub(crate) const ETHERNET_HEADER_LEN: usize = 14;

pub(crate) fn max_frame_len(mtu: u16) -> usize {
    usize::from(mtu) + ETHERNET_HEADER_LEN
}
