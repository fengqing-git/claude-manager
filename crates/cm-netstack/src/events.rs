use std::collections::VecDeque;
use std::net::SocketAddrV4;
use std::num::NonZeroUsize;
use std::time::{Duration, SystemTime};

use lru::LruCache;
use parking_lot::Mutex;
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::health::ProxyHealth;

const CHANNEL_CAPACITY: usize = 256;
const RECENT_REJECTIONS: usize = 100;
const THROTTLE_WINDOW: Duration = Duration::from_secs(10);
const THROTTLE_KEYS: NonZeroUsize = NonZeroUsize::new(1024).expect("non-zero constant");

/// State changes pushed to subscribers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetEvent {
    Health(ProxyHealth),
    Rejected {
        link: String,
        dst: SocketAddrV4,
        proto: Proto,
        reason: RejectReason,
    },
    LinkDown {
        link: String,
        error: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Proto {
    Tcp,
    Udp,
    /// Any other IP protocol number.
    Other(u8),
}

/// Why the gateway refused guest traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RejectReason {
    /// Destination is in the blocked table, or the protocol is not forwarded.
    Blocked,
    /// The proxy is marked down; new connections fail fast.
    ProxyDown,
    /// The proxy rejected our credentials.
    ProxyAuthFailed,
    /// Too many flows for this account.
    FlowLimit,
    /// The destination refused the connection (SOCKS REP 0x05).
    Refused,
    /// The proxy's ruleset forbids the destination (SOCKS REP 0x02).
    NotAllowed,
    NetworkUnreachable,
    HostUnreachable,
    /// The proxy failed or misbehaved.
    ProxyError,
    /// No proxy is set; nothing leaves the gateway.
    NoProxy,
    /// Too many new LAN connections in a short time.
    LanRateLimit,
}

impl RejectReason {
    pub const COUNT: usize = 11;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Blocked,
        Self::ProxyDown,
        Self::ProxyAuthFailed,
        Self::FlowLimit,
        Self::Refused,
        Self::NotAllowed,
        Self::NetworkUnreachable,
        Self::HostUnreachable,
        Self::ProxyError,
        Self::NoProxy,
        Self::LanRateLimit,
    ];

    /// Position of this reason in `NetStats::connect_fail`.
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// One entry of the recent-rejections log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub at: SystemTime,
    pub link: String,
    pub dst: SocketAddrV4,
    pub proto: Proto,
    pub reason: RejectReason,
}

/// Broadcasts events; rejections are throttled per destination and reason.
pub(crate) struct EventHub {
    tx: broadcast::Sender<NetEvent>,
    log: Mutex<RejectLog>,
}

struct RejectLog {
    last_sent: LruCache<(SocketAddrV4, RejectReason), Instant>,
    recent: VecDeque<Rejection>,
}

impl EventHub {
    pub(crate) fn new() -> Self {
        let (tx, _) = broadcast::channel(CHANNEL_CAPACITY);
        Self {
            tx,
            log: Mutex::new(RejectLog {
                last_sent: LruCache::new(THROTTLE_KEYS),
                recent: VecDeque::with_capacity(RECENT_REJECTIONS),
            }),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<NetEvent> {
        self.tx.subscribe()
    }

    pub(crate) fn emit(&self, event: NetEvent) {
        // Having no subscriber is normal.
        let _ = self.tx.send(event);
    }

    pub(crate) fn rejected(
        &self,
        link: &str,
        dst: SocketAddrV4,
        proto: Proto,
        reason: RejectReason,
    ) {
        let now = Instant::now();
        let should_send = {
            let mut log = self.log.lock();
            if log.recent.len() == RECENT_REJECTIONS {
                log.recent.pop_front();
            }
            log.recent.push_back(Rejection {
                at: SystemTime::now(),
                link: link.to_owned(),
                dst,
                proto,
                reason,
            });
            let key = (dst, reason);
            let throttled = log
                .last_sent
                .get(&key)
                .is_some_and(|&sent| now.saturating_duration_since(sent) < THROTTLE_WINDOW);
            if !throttled {
                log.last_sent.put(key, now);
            }
            !throttled
        };
        if should_send {
            self.emit(NetEvent::Rejected {
                link: link.to_owned(),
                dst,
                proto,
                reason,
            });
        }
    }

    pub(crate) fn recent_rejections(&self) -> Vec<Rejection> {
        self.log.lock().recent.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn dst(last: u8) -> SocketAddrV4 {
        SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, last), 443)
    }

    #[test]
    fn reason_indices_match_their_position() {
        for (position, reason) in RejectReason::ALL.iter().enumerate() {
            assert_eq!(reason.index(), position);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn throttles_repeats_per_destination_and_reason() {
        let hub = EventHub::new();
        let mut rx = hub.subscribe();

        for _ in 0..5 {
            hub.rejected("vm", dst(1), Proto::Tcp, RejectReason::Blocked);
        }
        hub.rejected("vm", dst(1), Proto::Tcp, RejectReason::ProxyDown);
        hub.rejected("vm", dst(2), Proto::Tcp, RejectReason::Blocked);
        assert_eq!(rx.len(), 3);

        tokio::time::advance(THROTTLE_WINDOW).await;
        hub.rejected("vm", dst(1), Proto::Tcp, RejectReason::Blocked);
        assert_eq!(rx.len(), 4);
        assert!(matches!(rx.try_recv(), Ok(NetEvent::Rejected { .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_only_the_most_recent_rejections() {
        let hub = EventHub::new();
        for i in 0..150u8 {
            hub.rejected("vm", dst(i), Proto::Udp, RejectReason::Blocked);
        }
        let recent = hub.recent_rejections();
        assert_eq!(recent.len(), RECENT_REJECTIONS);
        assert_eq!(recent[0].dst, dst(50));
        assert_eq!(recent[99].dst, dst(149));
    }
}
