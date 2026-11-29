//! LAN access: an account may let its guest reach private addresses directly from this
//! computer (TCP, UDP and ping), while everything else keeps going through the proxy.
//! Off by default; turning it off resets every LAN connection. See `docs/netstack.md`.

mod connector;
mod echo;
pub(crate) mod udp;

use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;

use self::connector::HostConnector;
pub use self::connector::LanConnector;
use crate::events::RejectReason;
use crate::limiter::TokenBucket;
use crate::policy;
use crate::socks5::GuestReject;

/// New LAN conversations (TCP connections, UDP flows, pings) per account: enough for any
/// ordinary use, slow enough that sweeping a network takes a long time.
const NEW_PER_SECOND: u32 = 100;
const NEW_BURST: u32 = 500;
/// LAN TCP connections open at once per account; they share the account's flow limit and
/// carry larger buffers than proxied ones.
pub(crate) const MAX_TCP: usize = 256;
/// LAN TCP connects in progress; more wait their turn.
const MAX_PENDING_CONNECTS: usize = 128;
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// LAN links are fast and close: larger windows and copies keep them busy.
pub(crate) const TCP_RX_BUFFER: usize = 1024 * 1024;
pub(crate) const TCP_TX_BUFFER: usize = 1024 * 1024;
pub(crate) const TCP_COPY_BUFFER: usize = 256 * 1024;
pub(crate) const MAX_UDP_FLOWS: usize = 256;
const MAX_PINGS: usize = 64;
pub(crate) const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether LAN access is on; `generation` changes with every switch, so connections opened
/// under an earlier setting can be told apart and reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LanSwitch {
    pub(crate) enabled: bool,
    pub(crate) generation: u64,
}

pub(crate) struct Lan {
    switch: watch::Sender<LanSwitch>,
    connector: RwLock<Arc<dyn LanConnector>>,
    budget: Mutex<TokenBucket>,
    pub(crate) connect_permits: Arc<Semaphore>,
    pub(crate) ping_permits: Arc<Semaphore>,
    tcp: Arc<SlotPool>,
    udp: Arc<SlotPool>,
}

impl Lan {
    pub(crate) fn new() -> Self {
        Self {
            switch: watch::channel(LanSwitch {
                enabled: false,
                generation: 0,
            })
            .0,
            connector: RwLock::new(Arc::new(HostConnector)),
            budget: Mutex::new(TokenBucket::new(NEW_PER_SECOND, NEW_BURST, Instant::now())),
            connect_permits: Arc::new(Semaphore::new(MAX_PENDING_CONNECTS)),
            ping_permits: Arc::new(Semaphore::new(MAX_PINGS)),
            tcp: SlotPool::new(MAX_TCP),
            udp: SlotPool::new(MAX_UDP_FLOWS),
        }
    }

    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.switch.send_if_modified(|switch| {
            if switch.enabled == enabled {
                return false;
            }
            switch.enabled = enabled;
            switch.generation += 1;
            true
        });
    }

    pub(crate) fn current(&self) -> LanSwitch {
        *self.switch.borrow()
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<LanSwitch> {
        self.switch.subscribe()
    }

    /// The generation to open a LAN conversation under, if `dst` may be reached directly.
    pub(crate) fn admits(&self, dst: Ipv4Addr) -> Option<u64> {
        let switch = self.current();
        (switch.enabled && policy::is_lan_ip(dst)).then_some(switch.generation)
    }

    /// Takes one unit of the new-conversation budget.
    pub(crate) fn take_budget(&self) -> bool {
        self.budget.lock().try_take(Instant::now())
    }

    pub(crate) fn tcp_slot(&self) -> Option<Slot> {
        self.tcp.try_acquire()
    }

    pub(crate) fn udp_slot(&self) -> Option<Slot> {
        self.udp.try_acquire()
    }

    pub(crate) fn connector(&self) -> Arc<dyn LanConnector> {
        Arc::clone(&self.connector.read())
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(crate) fn set_connector(&self, connector: Arc<dyn LanConnector>) {
        *self.connector.write() = connector;
    }
}

/// Caps one kind of LAN conversation per account.
pub(crate) struct SlotPool {
    active: AtomicUsize,
    max: usize,
}

/// One unit of a [`SlotPool`], returned on drop.
pub(crate) struct Slot(Arc<SlotPool>);

impl SlotPool {
    fn new(max: usize) -> Arc<Self> {
        Arc::new(Self {
            active: AtomicUsize::new(0),
            max,
        })
    }

    fn try_acquire(self: &Arc<Self>) -> Option<Slot> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.max).then_some(active + 1)
            })
            .ok()?;
        Some(Slot(Arc::clone(self)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What the guest sees when this computer could not connect, and why it is recorded.
pub(crate) fn connect_failure(error: &io::Error) -> (GuestReject, RejectReason) {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => (GuestReject::Reset, RejectReason::Refused),
        io::ErrorKind::NetworkUnreachable => (
            GuestReject::NetworkUnreachable,
            RejectReason::NetworkUnreachable,
        ),
        // A host firewall, or a broadcast address without SO_BROADCAST.
        io::ErrorKind::PermissionDenied => (GuestReject::AdminProhibited, RejectReason::NotAllowed),
        _ => (GuestReject::HostUnreachable, RejectReason::HostUnreachable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_only_for_private_addresses() {
        let lan = Lan::new();
        let nas = Ipv4Addr::new(192, 168, 1, 20);
        assert_eq!(lan.admits(nas), None);
        lan.set_enabled(true);
        assert_eq!(lan.admits(nas), Some(1));
        assert_eq!(lan.admits(Ipv4Addr::new(100, 100, 1, 1)), Some(1));
        for never in [
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(169, 254, 169, 254),
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(224, 0, 0, 251),
        ] {
            assert_eq!(lan.admits(never), None, "{never}");
        }
    }

    #[test]
    fn every_change_bumps_the_generation_and_repeats_do_not() {
        let lan = Lan::new();
        lan.set_enabled(false);
        assert_eq!(lan.current().generation, 0);
        lan.set_enabled(true);
        lan.set_enabled(true);
        assert_eq!(lan.current().generation, 1);
        lan.set_enabled(false);
        assert_eq!(
            lan.current(),
            LanSwitch {
                enabled: false,
                generation: 2
            }
        );
        assert_eq!(lan.admits(Ipv4Addr::new(10, 0, 0, 1)), None);
    }

    #[test]
    fn budget_allows_a_burst_then_the_steady_rate() {
        let lan = Lan::new();
        let burst = (0..NEW_BURST * 2).filter(|_| lan.take_budget()).count();
        assert!(
            (NEW_BURST as usize..NEW_BURST as usize + 5).contains(&burst),
            "{burst}"
        );
    }

    #[test]
    fn slots_are_capped_and_returned() {
        let pool = SlotPool::new(2);
        let first = pool.try_acquire().expect("first");
        let _second = pool.try_acquire().expect("second");
        assert!(pool.try_acquire().is_none());
        drop(first);
        assert!(pool.try_acquire().is_some());
    }

    #[test]
    fn connect_errors_map_to_what_the_guest_expects() {
        let of = |kind| connect_failure(&io::Error::from(kind));
        assert_eq!(
            of(io::ErrorKind::ConnectionRefused),
            (GuestReject::Reset, RejectReason::Refused)
        );
        assert_eq!(
            of(io::ErrorKind::NetworkUnreachable).0,
            GuestReject::NetworkUnreachable
        );
        assert_eq!(
            of(io::ErrorKind::PermissionDenied).0,
            GuestReject::AdminProhibited
        );
        assert_eq!(of(io::ErrorKind::TimedOut).0, GuestReject::HostUnreachable);
        assert_eq!(
            of(io::ErrorKind::HostUnreachable).1,
            RejectReason::HostUnreachable
        );
    }
}
