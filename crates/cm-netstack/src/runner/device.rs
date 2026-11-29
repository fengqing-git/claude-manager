//! smoltcp device backed by the link's bounded transmit queue.

use std::sync::Arc;

use bytes::BytesMut;
use smoltcp::phy::{self, DeviceCapabilities, Medium};
use smoltcp::time::Instant;
use tokio::sync::mpsc::{self, Permit};

use crate::link::{Frame, max_frame_len};
use crate::stats::Stats;

/// Receives exactly the frame staged by the runner; transmits only while the queue
/// to the guest has room, so smoltcp defers its egress instead of dropping it.
pub(crate) struct LinkDevice {
    staged: Option<Frame>,
    to_guest: mpsc::Sender<Frame>,
    mtu: u16,
    is_exhausted: bool,
    stats: Arc<Stats>,
}

impl LinkDevice {
    pub(crate) fn new(to_guest: mpsc::Sender<Frame>, mtu: u16, stats: Arc<Stats>) -> Self {
        Self {
            staged: None,
            to_guest,
            mtu,
            is_exhausted: false,
            stats,
        }
    }

    pub(crate) fn stage(&mut self, frame: Frame) {
        self.staged = Some(frame);
    }

    pub(crate) fn clear_staged(&mut self) {
        self.staged = None;
    }

    /// Queues a frame the gateway built itself; dropped if the queue is full.
    pub(crate) fn send(&self, frame: Frame) -> bool {
        let is_queued = self.to_guest.try_send(frame).is_ok();
        if !is_queued {
            self.stats.tx_dropped.inc();
        }
        is_queued
    }

    /// Whether smoltcp found the queue full since the last call.
    pub(crate) fn take_exhausted(&mut self) -> bool {
        std::mem::take(&mut self.is_exhausted)
    }
}

impl phy::Device for LinkDevice {
    type RxToken<'a> = RxToken;
    type TxToken<'a> = TxToken<'a>;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let frame = self.staged.take()?;
        // A reply that finds the queue full is lost; TCP retransmits.
        let permit = self.to_guest.try_reserve().ok();
        Some((
            RxToken(frame),
            TxToken {
                permit,
                stats: &self.stats,
            },
        ))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        match self.to_guest.try_reserve() {
            Ok(permit) => Some(TxToken {
                permit: Some(permit),
                stats: &self.stats,
            }),
            Err(_) => {
                self.is_exhausted = true;
                None
            }
        }
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ethernet;
        capabilities.max_transmission_unit = max_frame_len(self.mtu);
        capabilities
    }
}

pub(crate) struct RxToken(Frame);

impl phy::RxToken for RxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.0)
    }
}

pub(crate) struct TxToken<'a> {
    permit: Option<Permit<'a, Frame>>,
    stats: &'a Stats,
}

impl phy::TxToken for TxToken<'_> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buffer = BytesMut::zeroed(len);
        let result = f(&mut buffer);
        match self.permit {
            Some(permit) => permit.send(buffer.freeze()),
            None => self.stats.tx_dropped.inc(),
        }
        result
    }
}
