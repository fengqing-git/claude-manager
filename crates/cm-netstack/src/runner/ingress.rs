//! What the runner does with each classified guest frame.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::SystemTime;

use bytes::Bytes;
use smoltcp::wire::{EthernetAddress, Icmpv4DstUnreachable};
use tokio::time::Instant;
use tracing::debug;

use super::LinkRunner;
use super::link_core::NewFlow;
use crate::classify::{self, DropKind, Echo, TcpSegment, Udp, UdpService, Unreachable, Verdict};
use crate::dialer::Dialer;
use crate::dns::Transport;
use crate::events::{Proto, RejectReason};
use crate::flow::{
    FlowContext, FlowCounters, FlowKey, FlowKind, run_direct, run_local_dns, run_proxied,
};
use crate::health::ProxyHealth;
use crate::lan::udp::{Forwarded, UdpFlowParts, UdpKey};
use crate::lan::{self, Slot};
use crate::link::Frame;
use crate::packet::{self, L2};
use crate::policy;
use crate::sntp;

const DNS_PORT: u16 = 53;
/// IPv4 plus UDP header: larger UDP replies would need fragmentation.
const IP_UDP_HEADERS: usize = 28;

/// Where a new flow's bytes come from.
enum Upstream {
    Proxy(Arc<Dialer>),
    /// DNS over TCP answered by the gateway; reset with the proxy like proxied flows.
    LocalDns(Arc<Dialer>),
    Lan {
        generation: u64,
        slot: Slot,
    },
}

impl LinkRunner {
    pub(super) fn ingress(&mut self, frame: Frame) {
        if frame.len() > self.addressing.max_frame_len() {
            self.shared.stats.rx_truncated.inc();
            return;
        }
        match classify::classify(&frame, &self.addressing) {
            Verdict::Drop(DropKind::Ipv6) => self.shared.stats.ipv6_dropped.inc(),
            Verdict::Drop(DropKind::Other) => self.shared.stats.other_dropped.inc(),
            Verdict::ArpRequest {
                sender_mac,
                sender_ip,
                target_ip,
            } => {
                let reply =
                    packet::arp_reply(self.addressing.gw_mac, target_ip, sender_mac, sender_ip);
                self.send(reply);
            }
            Verdict::ArpReply => self.core.lock().ingress(frame.clone()),
            Verdict::Udp(udp) => self.udp(&udp),
            Verdict::EchoRequest(echo) if echo.dst_is_local => self.echo(&echo),
            Verdict::EchoRequest(echo) => self.lan_echo(&echo),
            Verdict::Tcp(segment) => self.tcp(&segment, &frame),
            Verdict::ProtocolUnreachable(unreachable) => self.protocol_unreachable(&unreachable),
        }
    }

    fn udp(&mut self, udp: &Udp<'_>) {
        match udp.service {
            UdpService::Dns => self.dns_query(udp),
            UdpService::Sntp => {
                if let Some(reply) =
                    sntp::reply(udp.payload, self.addressing.gw_ip, SystemTime::now())
                {
                    self.send(packet::udp(
                        self.l2_to(udp.guest_mac),
                        udp.dst,
                        udp.src,
                        &reply,
                    ));
                }
            }
            UdpService::Unreachable => {
                if let Some(generation) = self.lan_target(*udp.dst.ip()) {
                    self.lan_udp(udp, generation);
                    return;
                }
                self.shared.stats.udp_blocked.inc();
                self.shared
                    .events
                    .rejected(&self.name, udp.dst, Proto::Udp, RejectReason::Blocked);
                self.unsolicited_unreachable(
                    udp.guest_mac,
                    *udp.src.ip(),
                    Icmpv4DstUnreachable::PortUnreachable,
                    udp.quote,
                );
            }
            UdpService::Ignored => self.shared.stats.udp_blocked.inc(),
        }
    }

    /// Answered from the destination the guest asked, whatever address that was.
    fn dns_query(&mut self, udp: &Udp<'_>) {
        let Ok(permit) = Arc::clone(&self.shared.dns_permits).try_acquire_owned() else {
            if let Some(reply) = self.shared.dns.overloaded(udp.payload) {
                self.send(packet::udp(
                    self.l2_to(udp.guest_mac),
                    udp.dst,
                    udp.src,
                    &reply,
                ));
            }
            return;
        };
        let shared = Arc::clone(&self.shared);
        let to_guest = self.pumps.to_guest.clone();
        let l2 = self.l2_to(udp.guest_mac);
        let (from, to) = (udp.dst, udp.src);
        let query = udp.payload.to_vec();
        let max_reply = usize::from(self.addressing.mtu) - IP_UDP_HEADERS;
        self.tasks.spawn(async move {
            let _permit = permit;
            let health = shared.health.current();
            let transport = Transport::Udp { max_reply };
            if let Some(reply) = shared.dns.handle(&query, transport, health).await
                && to_guest
                    .try_send(packet::udp(l2, from, to, &reply))
                    .is_err()
            {
                shared.stats.tx_dropped.inc();
            }
        });
    }

    fn echo(&self, echo: &Echo<'_>) {
        let reply = packet::icmp_echo_reply(
            self.l2_to(echo.guest_mac),
            echo.dst,
            echo.src,
            echo.ident,
            echo.seq_no,
            echo.data,
        );
        if self.send(reply) {
            self.shared.stats.icmp_sent.inc();
        }
    }

    fn protocol_unreachable(&mut self, unreachable: &Unreachable<'_>) {
        self.shared.stats.other_dropped.inc();
        let dst = SocketAddrV4::new(unreachable.dst, 0);
        let proto = Proto::Other(unreachable.protocol);
        self.shared
            .events
            .rejected(&self.name, dst, proto, RejectReason::Blocked);
        self.unsolicited_unreachable(
            unreachable.guest_mac,
            unreachable.src,
            Icmpv4DstUnreachable::ProtoUnreachable,
            unreachable.quote,
        );
    }

    fn tcp(&mut self, segment: &TcpSegment<'_>, frame: &Frame) {
        let key = FlowKey {
            guest: segment.src,
            remote: segment.dst,
        };
        {
            let mut core = self.core.lock();
            if let Some(id) = core.flow_id(&key) {
                if core.is_pending(id) {
                    // Retransmitted SYNs wait for the proxy; a reset cancels the attempt
                    // (smoltcp would otherwise send the socket back to LISTEN).
                    if segment.rst
                        && let Some(task) = core.cancel_pending(id)
                    {
                        task.abort();
                    }
                    return;
                }
                if !(segment.is_initial_syn() && core.is_reusable(id)) {
                    core.ingress(frame.clone());
                    return;
                }
                // The ports are reused while the old connection lingers in TIME-WAIT.
                if let Some(task) = core.remove_flow(id) {
                    task.abort();
                }
            }
        }
        if segment.dst_is_local {
            if segment.dst.port() == DNS_PORT && segment.is_initial_syn() {
                let dialer = self.shared.dialer();
                self.open_flow(segment, frame, Upstream::LocalDns(dialer));
            } else {
                // Nothing listens there: smoltcp answers with a reset.
                self.core.lock().ingress(frame.clone());
            }
            return;
        }
        if segment.dst.port() != 0
            && let Some(generation) = self.lan_target(*segment.dst.ip())
        {
            self.lan_tcp(segment, frame, generation);
            return;
        }
        if policy::is_blocked_tcp(segment.dst) {
            if segment.is_initial_syn() {
                let code = Icmpv4DstUnreachable::CommProhibited;
                self.refuse(segment, RejectReason::Blocked, code);
            }
            return;
        }
        if !segment.is_initial_syn() {
            // A segment of no known connection: smoltcp answers with a reset.
            self.core.lock().ingress(frame.clone());
            return;
        }
        let code = Icmpv4DstUnreachable::NetUnreachable;
        let dialer = self.shared.dialer();
        if !dialer.has_upstream() {
            self.refuse(segment, RejectReason::NoProxy, code);
            return;
        }
        match self.shared.health.current() {
            ProxyHealth::Down => self.refuse(segment, RejectReason::ProxyDown, code),
            ProxyHealth::AuthFailed => self.refuse(segment, RejectReason::ProxyAuthFailed, code),
            _ => self.open_flow(segment, frame, Upstream::Proxy(dialer)),
        }
    }

    /// The LAN switch generation to use when `dst` may be reached directly.
    fn lan_target(&self, dst: Ipv4Addr) -> Option<u64> {
        if self.addressing.is_in_subnet(dst) {
            return None;
        }
        self.shared.lan.admits(dst)
    }

    fn lan_tcp(&mut self, segment: &TcpSegment<'_>, frame: &Frame, generation: u64) {
        if !segment.is_initial_syn() {
            // A segment of no known connection: smoltcp answers with a reset.
            self.core.lock().ingress(frame.clone());
            return;
        }
        if segment.dst.port() == DNS_PORT {
            // DNS stays with the gateway, so queries never leave through the LAN.
            let dialer = self.shared.dialer();
            self.open_flow(segment, frame, Upstream::LocalDns(dialer));
            return;
        }
        let reason = if !self.shared.lan.take_budget() {
            RejectReason::LanRateLimit
        } else if let Some(slot) = self.shared.lan.tcp_slot() {
            self.shared.stats.lan_tcp_total.inc();
            self.open_flow(segment, frame, Upstream::Lan { generation, slot });
            return;
        } else {
            RejectReason::FlowLimit
        };
        self.shared.stats.connect_failed(reason);
        self.shared
            .events
            .rejected(&self.name, segment.dst, Proto::Tcp, reason);
        // Without a listening socket smoltcp answers the SYN with a reset.
        self.core.lock().ingress(frame.clone());
    }

    fn lan_udp(&mut self, udp: &Udp<'_>, generation: u64) {
        let key = UdpKey {
            guest: udp.src,
            remote: udp.dst,
        };
        let payload = match self
            .lan_udp
            .forward(key, Bytes::copy_from_slice(udp.payload))
        {
            Forwarded::Sent => return,
            Forwarded::Dropped => {
                self.shared.stats.lan_udp_dropped.inc();
                return;
            }
            Forwarded::NoFlow(payload) => payload,
        };
        let slot = if self.shared.lan.take_budget() {
            self.shared.lan.udp_slot().ok_or(RejectReason::FlowLimit)
        } else {
            Err(RejectReason::LanRateLimit)
        };
        let slot = match slot {
            Ok(slot) => slot,
            Err(reason) => {
                self.shared.stats.connect_failed(reason);
                self.shared
                    .events
                    .rejected(&self.name, udp.dst, Proto::Udp, reason);
                self.unsolicited_unreachable(
                    udp.guest_mac,
                    *udp.src.ip(),
                    Icmpv4DstUnreachable::CommProhibited,
                    udp.quote,
                );
                return;
            }
        };
        self.shared.stats.lan_udp_total.inc();
        let parts = UdpFlowParts {
            generation,
            connector: self.shared.lan.connector(),
            l2: self.l2_to(udp.guest_mac),
            to_guest: self.pumps.to_guest.clone(),
            stats: Arc::clone(&self.shared.stats),
            max_reply: usize::from(self.addressing.mtu) - IP_UDP_HEADERS,
        };
        self.lan_udp.open(key, payload, slot, parts);
    }

    /// Pings this computer sends on the guest's behalf; the guest gets an echo reply only
    /// when the LAN host answered.
    fn lan_echo(&mut self, echo: &Echo<'_>) {
        let Some(generation) = self.lan_target(echo.dst) else {
            self.shared.stats.other_dropped.inc();
            return;
        };
        if !self.shared.lan.take_budget() {
            self.shared.stats.connect_failed(RejectReason::LanRateLimit);
            return;
        }
        let Ok(permit) = Arc::clone(&self.shared.lan.ping_permits).try_acquire_owned() else {
            self.shared.stats.other_dropped.inc();
            return;
        };
        self.shared.stats.lan_pings.inc();
        let reply = packet::icmp_echo_reply(
            self.l2_to(echo.guest_mac),
            echo.dst,
            echo.src,
            echo.ident,
            echo.seq_no,
            echo.data,
        );
        let (dst, data) = (echo.dst, echo.data.to_vec());
        let connector = self.shared.lan.connector();
        let shared = Arc::clone(&self.shared);
        let to_guest = self.pumps.to_guest.clone();
        self.tasks.spawn(async move {
            let _permit = permit;
            let answered = connector.echo(dst, &data, lan::PING_TIMEOUT).await;
            if !matches!(answered, Ok(true)) || shared.lan.current().generation != generation {
                return;
            }
            if to_guest.try_send(reply).is_ok() {
                shared.stats.icmp_sent.inc();
            } else {
                shared.stats.tx_dropped.inc();
            }
        });
    }

    fn refuse(&self, segment: &TcpSegment<'_>, reason: RejectReason, code: Icmpv4DstUnreachable) {
        debug!(link = %self.name, dst = %segment.dst, ?reason, "connection refused");
        self.shared.stats.connect_failed(reason);
        self.shared
            .events
            .rejected(&self.name, segment.dst, Proto::Tcp, reason);
        self.send_unreachable(segment.guest_mac, *segment.src.ip(), code, segment.quote);
    }

    fn open_flow(&mut self, segment: &TcpSegment<'_>, frame: &Frame, upstream: Upstream) {
        let (kind, epoch) = match &upstream {
            Upstream::Proxy(dialer) => (FlowKind::Proxied, dialer.epoch()),
            Upstream::LocalDns(dialer) => (FlowKind::LocalDns, dialer.epoch()),
            Upstream::Lan { generation, .. } => (FlowKind::Lan, *generation),
        };
        let Some(slot) = self.shared.flow_limit.try_acquire() else {
            self.shared.stats.connect_failed(RejectReason::FlowLimit);
            self.shared.events.rejected(
                &self.name,
                segment.dst,
                Proto::Tcp,
                RejectReason::FlowLimit,
            );
            // Without a listening socket smoltcp answers the SYN with a reset.
            self.core.lock().ingress(frame.clone());
            return;
        };
        let id = self.shared.next_flow_id();
        let counters = Arc::new(FlowCounters::default());
        let new = NewFlow {
            id,
            kind,
            epoch,
            slot,
            host_hint: self.shared.dns.host_hint(*segment.dst.ip()),
            counters: Arc::clone(&counters),
        };
        if !self.core.lock().open(frame.clone(), segment, new) {
            return;
        }
        let flow = FlowContext {
            id,
            kind,
            dst: segment.dst,
            link: Arc::clone(&self.name),
            core: Arc::clone(&self.core),
            notify: Arc::clone(&self.notify),
            counters,
            shared: Arc::clone(&self.shared),
        };
        let task = match upstream {
            Upstream::Proxy(dialer) => self.tasks.spawn(run_proxied(flow, dialer)),
            Upstream::LocalDns(_) => self.tasks.spawn(run_local_dns(flow)),
            Upstream::Lan { slot, .. } => {
                let connector = self.shared.lan.connector();
                let permits = Arc::clone(&self.shared.lan.connect_permits);
                self.tasks.spawn(run_direct(flow, connector, permits, slot))
            }
        };
        self.task_flows.insert(task.id(), id);
        self.core.lock().set_task(id, task);
    }

    /// Port and protocol unreachable errors are rate limited per link.
    fn unsolicited_unreachable(
        &mut self,
        guest_mac: EthernetAddress,
        guest_ip: Ipv4Addr,
        code: Icmpv4DstUnreachable,
        quote: &[u8],
    ) {
        if self.icmp_budget.try_take(Instant::now()) {
            self.send_unreachable(guest_mac, guest_ip, code, quote);
        }
    }

    fn send_unreachable(
        &self,
        guest_mac: EthernetAddress,
        guest_ip: Ipv4Addr,
        code: Icmpv4DstUnreachable,
        quote: &[u8],
    ) {
        let frame = packet::icmp_unreachable(
            self.l2_to(guest_mac),
            self.addressing.gw_ip,
            guest_ip,
            code,
            quote,
        );
        if self.send(frame) {
            self.shared.stats.icmp_sent.inc();
        }
    }

    fn l2_to(&self, dst: EthernetAddress) -> L2 {
        L2 {
            src: self.addressing.gw_mac,
            dst,
        }
    }

    /// Queues a frame the gateway built itself; dropped if the queue is full.
    fn send(&self, frame: Frame) -> bool {
        let is_queued = self.pumps.to_guest.try_send(frame).is_ok();
        if !is_queued {
            self.shared.stats.tx_dropped.inc();
        }
        is_queued
    }
}
