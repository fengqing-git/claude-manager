use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;

use crate::events::RejectReason;

/// Number of entries in [`NetStats::connect_fail`].
pub const N_REASONS: usize = RejectReason::COUNT;

const LATENCY_SAMPLES: usize = 512;

/// What an account exchanged with the outside world through its proxy, summed over all
/// links: TCP payload both ways plus the DNS messages to and from the resolvers. Protocol
/// overhead and what the gateway answers itself (cached DNS, ICMP, time) do not count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Traffic {
    /// Bytes from the account to the outside world.
    pub up: u64,
    /// Bytes from the outside world to the account.
    pub down: u64,
}

/// Point-in-time counters for one account, summed over all links.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetStats {
    /// Guest to upstream payload bytes.
    pub bytes_up: u64,
    /// Upstream to guest payload bytes.
    pub bytes_down: u64,
    /// DNS query bytes sent to the resolvers.
    pub dns_bytes_up: u64,
    /// DNS response bytes received from the resolvers.
    pub dns_bytes_down: u64,
    pub flows_active: u64,
    pub flows_total: u64,
    /// Refused TCP connections, indexed by [`RejectReason::index`].
    pub connect_fail: [u64; N_REASONS],
    pub dns_queries: u64,
    pub dns_hits: u64,
    /// Queries answered with SERVFAIL.
    pub dns_fail: u64,
    pub dns_latency_p50: Option<Duration>,
    pub dns_latency_p95: Option<Duration>,
    pub udp_blocked: u64,
    pub ipv6_dropped: u64,
    /// Non-IP frames, fragments and malformed or misaddressed packets.
    pub other_dropped: u64,
    pub icmp_sent: u64,
    pub frames_in: u64,
    pub frames_out: u64,
    pub tx_enobufs_retries: u64,
    /// Datagrams longer than the link MTU allows.
    pub rx_truncated: u64,
    /// Frames discarded because the transmit queue was full.
    pub tx_dropped: u64,
    /// Payload exchanged directly with LAN destinations (TCP and UDP); not part of
    /// [`Traffic`], which counts what goes through the proxy.
    pub lan_bytes_up: u64,
    pub lan_bytes_down: u64,
    /// LAN conversations opened: TCP connections, UDP flows and pings.
    pub lan_tcp_total: u64,
    pub lan_udp_total: u64,
    pub lan_pings: u64,
    /// LAN datagrams dropped: queue full, or a reply too large for one frame.
    pub lan_udp_dropped: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Counter(AtomicU64);

impl Counter {
    pub(crate) fn inc(&self) {
        self.add(1);
    }

    pub(crate) fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn sub(&self, n: u64) {
        self.0.fetch_sub(n, Ordering::Relaxed);
    }

    pub(crate) fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Stats {
    pub(crate) bytes_up: Counter,
    pub(crate) bytes_down: Counter,
    pub(crate) dns_bytes_up: Counter,
    pub(crate) dns_bytes_down: Counter,
    pub(crate) flows_active: Counter,
    pub(crate) flows_total: Counter,
    connect_fail: [Counter; N_REASONS],
    pub(crate) dns_queries: Counter,
    pub(crate) dns_hits: Counter,
    pub(crate) dns_fail: Counter,
    dns_latency: Mutex<VecDeque<Duration>>,
    pub(crate) udp_blocked: Counter,
    pub(crate) ipv6_dropped: Counter,
    pub(crate) other_dropped: Counter,
    pub(crate) icmp_sent: Counter,
    pub(crate) frames_in: Counter,
    pub(crate) frames_out: Counter,
    pub(crate) tx_enobufs_retries: Counter,
    pub(crate) rx_truncated: Counter,
    pub(crate) tx_dropped: Counter,
    pub(crate) lan_bytes_up: Counter,
    pub(crate) lan_bytes_down: Counter,
    pub(crate) lan_tcp_total: Counter,
    pub(crate) lan_udp_total: Counter,
    pub(crate) lan_pings: Counter,
    pub(crate) lan_udp_dropped: Counter,
}

impl Stats {
    pub(crate) fn connect_failed(&self, reason: RejectReason) {
        self.connect_fail[reason.index()].inc();
    }

    pub(crate) fn dns_latency(&self, latency: Duration) {
        let mut samples = self.dns_latency.lock();
        if samples.len() == LATENCY_SAMPLES {
            samples.pop_front();
        }
        samples.push_back(latency);
    }

    /// Four relaxed loads: cheap enough to read every second.
    pub(crate) fn traffic(&self) -> Traffic {
        Traffic {
            up: self.bytes_up.get().saturating_add(self.dns_bytes_up.get()),
            down: self
                .bytes_down
                .get()
                .saturating_add(self.dns_bytes_down.get()),
        }
    }

    pub(crate) fn snapshot(&self) -> NetStats {
        let (p50, p95) = {
            let mut sorted: Vec<Duration> = self.dns_latency.lock().iter().copied().collect();
            sorted.sort_unstable();
            (percentile(&sorted, 50), percentile(&sorted, 95))
        };
        NetStats {
            bytes_up: self.bytes_up.get(),
            bytes_down: self.bytes_down.get(),
            dns_bytes_up: self.dns_bytes_up.get(),
            dns_bytes_down: self.dns_bytes_down.get(),
            flows_active: self.flows_active.get(),
            flows_total: self.flows_total.get(),
            connect_fail: std::array::from_fn(|i| self.connect_fail[i].get()),
            dns_queries: self.dns_queries.get(),
            dns_hits: self.dns_hits.get(),
            dns_fail: self.dns_fail.get(),
            dns_latency_p50: p50,
            dns_latency_p95: p95,
            udp_blocked: self.udp_blocked.get(),
            ipv6_dropped: self.ipv6_dropped.get(),
            other_dropped: self.other_dropped.get(),
            icmp_sent: self.icmp_sent.get(),
            frames_in: self.frames_in.get(),
            frames_out: self.frames_out.get(),
            tx_enobufs_retries: self.tx_enobufs_retries.get(),
            rx_truncated: self.rx_truncated.get(),
            tx_dropped: self.tx_dropped.get(),
            lan_bytes_up: self.lan_bytes_up.get(),
            lan_bytes_down: self.lan_bytes_down.get(),
            lan_tcp_total: self.lan_tcp_total.get(),
            lan_udp_total: self.lan_udp_total.get(),
            lan_pings: self.lan_pings.get(),
            lan_udp_dropped: self.lan_udp_dropped.get(),
        }
    }
}

/// Nearest-rank percentile of an ascending slice.
fn percentile(sorted: &[Duration], pct: usize) -> Option<Duration> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let samples: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(percentile(&samples, 50), Some(Duration::from_millis(50)));
        assert_eq!(percentile(&samples, 95), Some(Duration::from_millis(95)));
        assert_eq!(
            percentile(&samples[..1], 95),
            Some(Duration::from_millis(1))
        );
        assert_eq!(percentile(&[], 50), None);
    }

    #[test]
    fn latency_window_is_bounded() {
        let stats = Stats::default();
        for ms in 0..(LATENCY_SAMPLES as u64 + 100) {
            stats.dns_latency(Duration::from_millis(ms));
        }
        assert_eq!(stats.dns_latency.lock().len(), LATENCY_SAMPLES);
        let snapshot = stats.snapshot();
        assert!(snapshot.dns_latency_p50 >= Some(Duration::from_millis(100)));
    }

    #[test]
    fn connect_failures_are_counted_per_reason() {
        let stats = Stats::default();
        stats.connect_failed(RejectReason::Refused);
        stats.connect_failed(RejectReason::Refused);
        stats.connect_failed(RejectReason::Blocked);
        let snapshot = stats.snapshot();
        assert_eq!(snapshot.connect_fail[RejectReason::Refused.index()], 2);
        assert_eq!(snapshot.connect_fail[RejectReason::Blocked.index()], 1);
        assert_eq!(snapshot.connect_fail.iter().sum::<u64>(), 3);
    }
}
