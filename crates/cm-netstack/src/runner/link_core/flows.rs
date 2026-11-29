//! Flow lifecycle on a link: open on SYN, release or refuse after CONNECT, reset,
//! and removal once the socket has closed.

use std::sync::Arc;
use std::time::Duration;

use smoltcp::socket::tcp;
use smoltcp::wire::{Icmpv4DstUnreachable, IpListenEndpoint};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::LinkCore;
use crate::classify::TcpSegment;
use crate::flow::{
    Flow, FlowCounters, FlowId, FlowInfo, FlowKey, FlowKind, FlowSlot, FlowState, SocketSlot,
};
use crate::lan;
use crate::link::Frame;
use crate::packet::{self, L2};
use crate::socks5::GuestReject;

const RX_BUFFER: usize = 64 * 1024;
const TX_BUFFER: usize = 128 * 1024;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(120);
/// smoltcp counts the timeout from the last segment received, so an idle connection
/// needs probes to stay open; a guest that vanished stops answering and is dropped.
const SOCKET_KEEPALIVE: Duration = Duration::from_secs(60);
/// A finished flow whose socket still has not closed is dropped after this long.
const LINGER_LIMIT: Duration = Duration::from_secs(150);

/// What the runner knows about a flow it is about to open.
pub(crate) struct NewFlow {
    pub(crate) id: FlowId,
    pub(crate) kind: FlowKind,
    pub(crate) epoch: u64,
    pub(crate) slot: FlowSlot,
    pub(crate) host_hint: Option<Arc<str>>,
    pub(crate) counters: Arc<FlowCounters>,
}

impl LinkCore {
    pub(crate) fn flow_id(&self, key: &FlowKey) -> Option<FlowId> {
        self.flows.id_of(key)
    }

    pub(crate) fn is_pending(&self, id: FlowId) -> bool {
        self.flows
            .get(id)
            .is_some_and(|flow| matches!(flow.socket, SocketSlot::Pending(_)))
    }

    /// A flow in TIME-WAIT or closed may be replaced by a new SYN on the same ports.
    pub(crate) fn is_reusable(&self, id: FlowId) -> bool {
        match self.flows.get(id).map(|flow| flow.socket) {
            Some(SocketSlot::Active(handle)) => matches!(
                self.active.get::<tcp::Socket>(handle).state(),
                tcp::State::TimeWait | tcp::State::Closed
            ),
            _ => false,
        }
    }

    /// Creates the socket for a guest SYN and lets smoltcp take the SYN. Proxied and LAN
    /// flows stay paused, without SYN-ACK, until the upstream connection exists.
    pub(crate) fn open(&mut self, frame: Frame, segment: &TcpSegment<'_>, new: NewFlow) -> bool {
        let is_proxied = new.kind.waits_for_upstream();
        let (rx, tx) = match new.kind {
            FlowKind::Lan => (lan::TCP_RX_BUFFER, lan::TCP_TX_BUFFER),
            FlowKind::Proxied | FlowKind::LocalDns => (RX_BUFFER, TX_BUFFER),
        };
        let mut socket = tcp::Socket::new(
            tcp::SocketBuffer::new(vec![0; rx]),
            tcp::SocketBuffer::new(vec![0; tx]),
        );
        socket.set_nagle_enabled(false);
        socket.set_timeout(Some(SOCKET_TIMEOUT.into()));
        socket.set_keep_alive(Some(SOCKET_KEEPALIVE.into()));
        socket.pause_synack(is_proxied);
        let endpoint = IpListenEndpoint {
            addr: Some((*segment.dst.ip()).into()),
            port: segment.dst.port(),
        };
        if socket.listen(endpoint).is_err() {
            return false;
        }
        let handle = self.sockets(is_proxied).add(socket);
        self.ingress_into(frame, is_proxied);
        let sockets = self.sockets(is_proxied);
        // No listener may outlive the frame that created it, or it could take a later SYN.
        if sockets.get::<tcp::Socket>(handle).state() != tcp::State::SynReceived {
            sockets.remove(handle);
            return false;
        }
        self.flows.insert(Flow {
            id: new.id,
            key: FlowKey {
                guest: segment.src,
                remote: segment.dst,
            },
            socket: if is_proxied {
                SocketSlot::Pending(handle)
            } else {
                SocketSlot::Active(handle)
            },
            kind: new.kind,
            epoch: new.epoch,
            guest_mac: segment.guest_mac,
            syn_quote: segment.quote.into(),
            created: Instant::now(),
            counters: new.counters,
            host_hint: new.host_hint,
            task: None,
            finished_at: None,
            _slot: new.slot,
        });
        true
    }

    pub(crate) fn set_task(&mut self, id: FlowId, task: AbortHandle) {
        if let Some(flow) = self.flows.get_mut(id) {
            flow.task = Some(task);
        }
    }

    /// The proxy connected: release the SYN-ACK.
    pub(crate) fn activate(&mut self, id: FlowId) -> bool {
        let Some(flow) = self.flows.get_mut(id) else {
            return false;
        };
        let SocketSlot::Pending(handle) = flow.socket else {
            return false;
        };
        let handle = self.active.add(self.pending.remove(handle));
        self.active
            .get_mut::<tcp::Socket>(handle)
            .pause_synack(false);
        flow.socket = SocketSlot::Active(handle);
        true
    }

    /// The proxy could not connect: answer the guest's SYN with a reset or an ICMP error.
    pub(crate) fn reject(&mut self, id: FlowId, reject: GuestReject) {
        let Some(flow) = self.flows.get_mut(id) else {
            return;
        };
        let SocketSlot::Pending(handle) = flow.socket else {
            return;
        };
        let socket = self.pending.remove(handle);
        let Some(code) = unreachable_code(reject) else {
            // An aborted socket answers the SYN with RST|ACK on the next poll.
            let handle = self.active.add(socket);
            self.active.get_mut::<tcp::Socket>(handle).abort();
            flow.socket = SocketSlot::Active(handle);
            return;
        };
        let frame = packet::icmp_unreachable(
            L2 {
                src: self.addressing.gw_mac,
                dst: flow.guest_mac,
            },
            self.addressing.gw_ip,
            *flow.key.guest.ip(),
            code,
            &flow.syn_quote,
        );
        if self.device.send(frame) {
            self.stats.icmp_sent.inc();
        }
        self.flows.remove(id);
    }

    /// The guest reset a connection that was still waiting for the proxy.
    pub(crate) fn cancel_pending(&mut self, id: FlowId) -> Option<AbortHandle> {
        if self.is_pending(id) {
            self.remove_flow(id)
        } else {
            None
        }
    }

    /// Forgets a flow and its socket; returns its task if that is still running.
    pub(crate) fn remove_flow(&mut self, id: FlowId) -> Option<AbortHandle> {
        let flow = self.flows.remove(id)?;
        match flow.socket {
            SocketSlot::Pending(handle) => self.pending.remove(handle),
            SocketSlot::Active(handle) => self.active.remove(handle),
        };
        flow.task
    }

    pub(crate) fn task_finished(&mut self, id: FlowId, now: Instant) {
        self.flows.mark_finished(id, now);
        if let Some(SocketSlot::Active(handle)) = self.flows.get(id).map(|flow| flow.socket) {
            let socket = self.active.get_mut::<tcp::Socket>(handle);
            // No one is left to serve an open direction: reset instead of hanging.
            if socket.may_send() || socket.may_recv() || socket.state() == tcp::State::SynReceived {
                socket.abort();
            }
        }
    }

    /// Resets every flow opened under an older proxy configuration; LAN flows do not use
    /// the proxy and stay.
    pub(crate) fn reset_flows_before(&mut self, epoch: u64) -> Vec<AbortHandle> {
        self.reset_flows_where(|flow| flow.kind != FlowKind::Lan && flow.epoch < epoch)
    }

    /// Resets every LAN flow opened under an older LAN switch generation.
    pub(crate) fn reset_lan_flows_before(&mut self, generation: u64) -> Vec<AbortHandle> {
        self.reset_flows_where(|flow| flow.kind == FlowKind::Lan && flow.epoch < generation)
    }

    fn reset_flows_where(&mut self, condition: impl Fn(&Flow) -> bool) -> Vec<AbortHandle> {
        let mut tasks = Vec::new();
        for id in self.flows.ids() {
            let Some(flow) = self.flows.get_mut(id) else {
                continue;
            };
            if !condition(flow) {
                continue;
            }
            tasks.extend(flow.task.take());
            let handle = match flow.socket {
                SocketSlot::Pending(handle) => {
                    let handle = self.active.add(self.pending.remove(handle));
                    flow.socket = SocketSlot::Active(handle);
                    handle
                }
                SocketSlot::Active(handle) => handle,
            };
            self.active.get_mut::<tcp::Socket>(handle).abort();
        }
        tasks
    }

    pub(crate) fn finished_flows(&self) -> usize {
        self.flows.finished_len()
    }

    /// Removes finished flows whose socket has fully closed; returns how many remain.
    pub(crate) fn reap(&mut self, now: Instant) -> usize {
        for id in self.flows.finished() {
            let Some(flow) = self.flows.get(id) else {
                continue;
            };
            let is_closed = match flow.socket {
                SocketSlot::Pending(_) => true,
                SocketSlot::Active(handle) => {
                    let socket = self.active.get::<tcp::Socket>(handle);
                    // A cleared remote endpoint means the final RST or FIN exchange is over.
                    socket.state() == tcp::State::Closed && socket.remote_endpoint().is_none()
                }
            };
            let has_lingered = flow
                .finished_at
                .is_some_and(|at| now.saturating_duration_since(at) > LINGER_LIMIT);
            if is_closed || has_lingered {
                self.remove_flow(id);
            }
        }
        self.flows.finished_len()
    }

    pub(crate) fn flow_infos(&self, link: &str, now: Instant) -> Vec<FlowInfo> {
        self.flows
            .iter()
            .map(|flow| FlowInfo {
                id: flow.id,
                link: link.to_owned(),
                src_port: flow.key.guest.port(),
                dst: flow.key.remote,
                host_hint: flow.host_hint.as_deref().map(str::to_owned),
                state: self.public_state(flow),
                bytes_up: flow.counters.up.get(),
                bytes_down: flow.counters.down.get(),
                age: now.saturating_duration_since(flow.created),
            })
            .collect()
    }

    fn public_state(&self, flow: &Flow) -> FlowState {
        let SocketSlot::Active(handle) = flow.socket else {
            return FlowState::Connecting;
        };
        match self.active.get::<tcp::Socket>(handle).state() {
            _ if flow.finished_at.is_some() => FlowState::Closing,
            tcp::State::SynReceived => FlowState::Connecting,
            tcp::State::Established => FlowState::Established,
            _ => FlowState::Closing,
        }
    }
}

fn unreachable_code(reject: GuestReject) -> Option<Icmpv4DstUnreachable> {
    match reject {
        GuestReject::Reset => None,
        GuestReject::NetworkUnreachable => Some(Icmpv4DstUnreachable::NetUnreachable),
        GuestReject::HostUnreachable => Some(Icmpv4DstUnreachable::HostUnreachable),
        GuestReject::AdminProhibited => Some(Icmpv4DstUnreachable::CommProhibited),
    }
}
