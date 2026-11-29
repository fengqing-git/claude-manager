//! How a download inside Linux is going, measured at the gateway: the bytes the
//! VM's connections receive, the recent rate, and whether it has stalled.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_netstack::FlowInfo;
use tokio::time::Instant;

/// The rate shown to the user is the average over this long.
const RATE_WINDOW: Duration = Duration::from_secs(5);
/// An attempt is judged on what it received over this long. Linux backs off TCP
/// retransmissions to at most 120 s, so a connection that brought in next to
/// nothing for longer is not coming back by itself.
pub(crate) const STALL_WINDOW: Duration = Duration::from_secs(180);
/// Less than this over [`STALL_WINDOW`] (32 KiB/s on average) counts as a stall. At
/// that rate the ~180 MB binary alone takes over 1.5 hours, and the installer often
/// fetches it a second time under its own 10-minute limit, so such an attempt
/// practically never finishes; a fresh connection is often fast where an old one
/// crawls (M2).
pub(crate) const STALL_MIN_BYTES: u64 = 32 * 1024 * STALL_WINDOW.as_secs();

/// Bytes the guest received over one gateway link, summed across connections.
/// Connections come and go between snapshots; each counts from what it had when
/// first seen (or, for those already open at the start, from then on).
#[derive(Debug)]
pub(crate) struct LinkMeter {
    link: &'static str,
    seen: HashMap<u64, u64>,
    total: u64,
}

impl LinkMeter {
    /// Starts at zero; what `flows` already carried does not count.
    pub(crate) fn start(link: &'static str, flows: &[FlowInfo]) -> Self {
        let mut meter = Self {
            link,
            seen: HashMap::new(),
            total: 0,
        };
        meter.update(flows);
        meter.total = 0;
        meter
    }

    /// Folds in a snapshot of the gateway's connections; returns the running total.
    /// A connection that closed between snapshots loses what it got after the last one.
    pub(crate) fn update(&mut self, flows: &[FlowInfo]) -> u64 {
        let mut seen = HashMap::with_capacity(self.seen.len());
        for flow in flows.iter().filter(|flow| flow.link == self.link) {
            let before = self.seen.get(&flow.id).copied().unwrap_or(0);
            self.total = self
                .total
                .saturating_add(flow.bytes_down.saturating_sub(before));
            seen.insert(flow.id, flow.bytes_down);
        }
        self.seen = seen;
        self.total
    }
}

/// Timed samples of a growing byte count.
#[derive(Debug)]
pub(crate) struct Samples {
    started: Instant,
    /// Oldest first; one sample older than [`STALL_WINDOW`] stays as the baseline.
    samples: VecDeque<(Instant, u64)>,
}

impl Samples {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            started: now,
            samples: VecDeque::from([(now, 0)]),
        }
    }

    pub(crate) fn record(&mut self, now: Instant, total: u64) {
        self.samples.push_back((now, total));
        while self
            .samples
            .get(1)
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= STALL_WINDOW)
        {
            self.samples.pop_front();
        }
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.samples.back().map_or(0, |(_, total)| *total)
    }

    /// Bytes per second over the last [`RATE_WINDOW`].
    pub(crate) fn rate(&self, now: Instant) -> u64 {
        let (since, base) = self.at(now.checked_sub(RATE_WINDOW).unwrap_or(self.started));
        let seconds = now.saturating_duration_since(since).as_secs_f64();
        if seconds <= 0.0 {
            return 0;
        }
        // Rounded down to whole bytes per second.
        ((self.bytes().saturating_sub(base)) as f64 / seconds) as u64
    }

    /// Bytes received over the last [`STALL_WINDOW`] (or since the start, if sooner).
    pub(crate) fn recent(&self, now: Instant) -> u64 {
        let (_, base) = self.at(now.checked_sub(STALL_WINDOW).unwrap_or(self.started));
        self.bytes().saturating_sub(base)
    }

    /// A full window has passed with less than [`STALL_MIN_BYTES`] received.
    pub(crate) fn is_stalled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= STALL_WINDOW
            && self.recent(now) < STALL_MIN_BYTES
    }

    /// The newest sample at or before `at` (the oldest one if none is).
    fn at(&self, at: Instant) -> (Instant, u64) {
        self.samples
            .iter()
            .rev()
            .find(|(sampled, _)| *sampled <= at)
            .or(self.samples.front())
            .copied()
            .unwrap_or((self.started, 0))
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use cm_netstack::FlowState;

    use super::*;

    fn flow(id: u64, link: &str, bytes_down: u64) -> FlowInfo {
        FlowInfo {
            id,
            link: link.into(),
            src_port: 40000,
            dst: SocketAddrV4::new(Ipv4Addr::new(160, 79, 104, 10), 443),
            host_hint: None,
            state: FlowState::Established,
            bytes_up: 0,
            bytes_down,
            age: Duration::ZERO,
        }
    }

    #[test]
    fn counts_only_new_bytes_on_the_vm_link() {
        // A download on another link and an older VM connection were already running.
        let mut meter = LinkMeter::start("vm", &[flow(1, "vm", 500), flow(2, "other", 900)]);
        assert_eq!(
            meter.update(&[flow(1, "vm", 700), flow(2, "other", 5_000)]),
            200
        );
        // A new connection counts from zero; a closed one keeps what it brought.
        assert_eq!(meter.update(&[flow(3, "vm", 1_000)]), 1_200);
        assert_eq!(
            meter.update(&[flow(3, "vm", 1_500), flow(4, "vm", 10)]),
            1_710
        );
    }

    #[test]
    fn reports_the_recent_rate() {
        let start = Instant::now();
        let mut samples = Samples::new(start);
        for second in 1..=10 {
            samples.record(start + Duration::from_secs(second), second * 1_000_000);
        }
        let now = start + Duration::from_secs(10);
        assert_eq!(samples.bytes(), 10_000_000);
        assert_eq!(samples.rate(now), 1_000_000);
        assert!(!samples.is_stalled(now));
    }

    #[test]
    fn a_download_that_stops_is_a_stall_after_the_window() {
        let start = Instant::now();
        let mut samples = Samples::new(start);
        // 20 MB in the first minute, then nothing.
        for second in 1..=60 {
            samples.record(start + Duration::from_secs(second), second * 333_333);
        }
        for second in 61..=200 {
            samples.record(start + Duration::from_secs(second), 60 * 333_333);
            assert!(
                !samples.is_stalled(start + Duration::from_secs(second)),
                "{second}"
            );
        }
        for second in 201..=240 {
            samples.record(start + Duration::from_secs(second), 60 * 333_333);
        }
        assert!(samples.is_stalled(start + Duration::from_secs(240)));
        assert_eq!(samples.rate(start + Duration::from_secs(240)), 0);
    }

    #[test]
    fn a_crawl_below_the_floor_is_a_stall_but_a_slow_download_is_not() {
        let start = Instant::now();
        let (mut crawl, mut slow) = (Samples::new(start), Samples::new(start));
        for second in 1..=STALL_WINDOW.as_secs() {
            let at = start + Duration::from_secs(second);
            crawl.record(at, second * 28 * 1024);
            slow.record(at, second * 40 * 1024);
        }
        let now = start + STALL_WINDOW;
        assert!(crawl.is_stalled(now));
        assert!(!slow.is_stalled(now));
    }

    #[test]
    fn nothing_is_a_stall_before_a_full_window() {
        let start = Instant::now();
        let mut samples = Samples::new(start);
        samples.record(start + Duration::from_secs(170), 0);
        assert!(!samples.is_stalled(start + Duration::from_secs(170)));
        assert_eq!(samples.recent(start + Duration::from_secs(170)), 0);
    }
}
