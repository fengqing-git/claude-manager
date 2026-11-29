//! Guest TCP connections and their bookkeeping.

mod stream;
mod task;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use smoltcp::iface::SocketHandle;
use smoltcp::wire::EthernetAddress;
use tokio::task::AbortHandle;
use tokio::time::Instant;

pub(crate) use self::stream::SmolTcpStream;
pub(crate) use self::task::{FlowContext, run_direct, run_local_dns, run_proxied};
use crate::stats::{Counter, Stats};

pub(crate) type FlowId = u64;

/// A guest connection as shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowInfo {
    pub id: u64,
    pub link: String,
    pub src_port: u16,
    pub dst: SocketAddrV4,
    /// The name the guest last resolved to `dst`, if any.
    pub host_hint: Option<String>,
    pub state: FlowState,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub age: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowState {
    /// Waiting for the proxy, or for the guest to finish the handshake.
    Connecting,
    Established,
    Closing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct FlowKey {
    pub(crate) guest: SocketAddrV4,
    pub(crate) remote: SocketAddrV4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlowKind {
    /// Relayed through the proxy.
    Proxied,
    /// DNS over TCP served by the gateway itself.
    LocalDns,
    /// Connected from this computer to a LAN address; only with LAN access on.
    Lan,
}

impl FlowKind {
    /// Whether the guest's SYN waits for the upstream connection before it is answered.
    pub(crate) fn waits_for_upstream(self) -> bool {
        matches!(self, Self::Proxied | Self::Lan)
    }
}

/// Which socket set holds the flow's socket. Paused sockets are kept out of the
/// polled set: smoltcp reports them as always ready, which would make the runner spin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SocketSlot {
    Pending(SocketHandle),
    Active(SocketHandle),
}

#[derive(Debug, Default)]
pub(crate) struct FlowCounters {
    pub(crate) up: Counter,
    pub(crate) down: Counter,
}

pub(crate) struct Flow {
    pub(crate) id: FlowId,
    pub(crate) key: FlowKey,
    pub(crate) socket: SocketSlot,
    pub(crate) kind: FlowKind,
    /// Proxy configuration the flow was opened under; for LAN flows, the LAN switch
    /// generation.
    pub(crate) epoch: u64,
    pub(crate) guest_mac: EthernetAddress,
    /// The SYN's IP header plus 8 bytes, quoted by ICMP errors.
    pub(crate) syn_quote: Box<[u8]>,
    pub(crate) created: Instant,
    pub(crate) counters: Arc<FlowCounters>,
    pub(crate) host_hint: Option<Arc<str>>,
    pub(crate) task: Option<AbortHandle>,
    pub(crate) finished_at: Option<Instant>,
    pub(crate) _slot: FlowSlot,
}

/// Flows of one link, by ID and by 4-tuple.
#[derive(Default)]
pub(crate) struct FlowTable {
    by_key: HashMap<FlowKey, FlowId>,
    flows: HashMap<FlowId, Flow>,
    finished: HashSet<FlowId>,
}

impl FlowTable {
    pub(crate) fn insert(&mut self, flow: Flow) {
        self.by_key.insert(flow.key, flow.id);
        self.flows.insert(flow.id, flow);
    }

    pub(crate) fn get(&self, id: FlowId) -> Option<&Flow> {
        self.flows.get(&id)
    }

    pub(crate) fn get_mut(&mut self, id: FlowId) -> Option<&mut Flow> {
        self.flows.get_mut(&id)
    }

    pub(crate) fn id_of(&self, key: &FlowKey) -> Option<FlowId> {
        self.by_key.get(key).copied()
    }

    pub(crate) fn remove(&mut self, id: FlowId) -> Option<Flow> {
        let flow = self.flows.remove(&id)?;
        self.by_key.remove(&flow.key);
        self.finished.remove(&id);
        Some(flow)
    }

    pub(crate) fn mark_finished(&mut self, id: FlowId, now: Instant) {
        if let Some(flow) = self.flows.get_mut(&id) {
            flow.task = None;
            flow.finished_at = Some(now);
            self.finished.insert(id);
        }
    }

    /// Flows whose task has ended and that only wait for their socket to close.
    pub(crate) fn finished(&self) -> Vec<FlowId> {
        self.finished.iter().copied().collect()
    }

    pub(crate) fn finished_len(&self) -> usize {
        self.finished.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Flow> {
        self.flows.values()
    }

    pub(crate) fn ids(&self) -> Vec<FlowId> {
        self.flows.keys().copied().collect()
    }
}

/// Caps the number of flows across all links of an account.
pub(crate) struct FlowLimiter {
    active: AtomicUsize,
    max: usize,
    stats: Arc<Stats>,
}

/// One unit of flow capacity, returned when the flow record is dropped.
pub(crate) struct FlowSlot(Arc<FlowLimiter>);

impl FlowLimiter {
    pub(crate) fn new(max: usize, stats: Arc<Stats>) -> Arc<Self> {
        Arc::new(Self {
            active: AtomicUsize::new(0),
            max,
            stats,
        })
    }

    pub(crate) fn try_acquire(self: &Arc<Self>) -> Option<FlowSlot> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.max).then_some(active + 1)
            })
            .ok()?;
        self.stats.flows_active.inc();
        self.stats.flows_total.inc();
        Some(FlowSlot(Arc::clone(self)))
    }
}

impl Drop for FlowSlot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
        self.0.stats.flows_active.sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_hands_out_at_most_max_slots_and_takes_them_back() {
        let stats = Arc::new(Stats::default());
        let limiter = FlowLimiter::new(2, Arc::clone(&stats));
        let first = limiter.try_acquire().expect("first");
        let second = limiter.try_acquire().expect("second");
        assert!(limiter.try_acquire().is_none());
        assert_eq!(stats.flows_active.get(), 2);
        drop(first);
        assert!(limiter.try_acquire().is_some());
        drop(second);
        assert_eq!(stats.flows_active.get(), 0);
        assert_eq!(stats.flows_total.get(), 3);
    }
}
