use std::time::{Duration, Instant};

/// Decides when to ping a quiet peer and when to give the connection up. Any frame that opens
/// counts as a sign of life, a pong included.
pub struct KeepAlive {
    interval: Duration,
    timeout: Duration,
    last_heard: Instant,
    ping_sent: Option<Instant>,
    pings: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeepAliveAction {
    /// Nothing to do before [`KeepAlive::next_deadline`].
    Wait,
    /// Send [`Channel::ping`](crate::Channel::ping) with this payload.
    Ping(Vec<u8>),
    /// The peer stayed silent for the timeout after a ping: drop the connection.
    Dead,
}

impl KeepAlive {
    /// Pings after `interval` of silence and gives up `timeout` after an unanswered ping.
    pub fn new(now: Instant, interval: Duration, timeout: Duration) -> Self {
        Self {
            interval,
            timeout,
            last_heard: now,
            ping_sent: None,
            pings: 0,
        }
    }

    pub fn heard(&mut self, now: Instant) {
        self.last_heard = self.last_heard.max(now);
        self.ping_sent = None;
    }

    pub fn poll(&mut self, now: Instant) -> KeepAliveAction {
        if let Some(sent) = self.ping_sent {
            return if is_due(sent, self.timeout, now) {
                KeepAliveAction::Dead
            } else {
                KeepAliveAction::Wait
            };
        }
        if !is_due(self.last_heard, self.interval, now) {
            return KeepAliveAction::Wait;
        }
        self.ping_sent = Some(now);
        self.pings = self.pings.wrapping_add(1);
        KeepAliveAction::Ping(self.pings.to_be_bytes().to_vec())
    }

    /// When [`KeepAlive::poll`] next has something to do, if that time can be represented.
    pub fn next_deadline(&self) -> Option<Instant> {
        match self.ping_sent {
            Some(sent) => sent.checked_add(self.timeout),
            None => self.last_heard.checked_add(self.interval),
        }
    }
}

fn is_due(since: Instant, wait: Duration, now: Instant) -> bool {
    since.checked_add(wait).is_some_and(|due| due <= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_secs(30);
    const TIMEOUT: Duration = Duration::from_secs(10);

    #[test]
    fn pings_after_silence_and_gives_up_without_an_answer() {
        let start = Instant::now();
        let mut keepalive = KeepAlive::new(start, INTERVAL, TIMEOUT);
        assert_eq!(
            keepalive.poll(start + Duration::from_secs(29)),
            KeepAliveAction::Wait
        );
        assert_eq!(keepalive.next_deadline(), Some(start + INTERVAL));
        let pinged = start + INTERVAL;
        assert!(matches!(keepalive.poll(pinged), KeepAliveAction::Ping(_)));
        assert_eq!(
            keepalive.poll(pinged + Duration::from_secs(9)),
            KeepAliveAction::Wait
        );
        assert_eq!(keepalive.next_deadline(), Some(pinged + TIMEOUT));
        assert_eq!(keepalive.poll(pinged + TIMEOUT), KeepAliveAction::Dead);
    }

    #[test]
    fn any_traffic_counts_as_an_answer() {
        let start = Instant::now();
        let mut keepalive = KeepAlive::new(start, INTERVAL, TIMEOUT);
        let pinged = start + INTERVAL;
        let KeepAliveAction::Ping(first) = keepalive.poll(pinged) else {
            panic!("expected a ping");
        };
        keepalive.heard(pinged + Duration::from_secs(1));
        assert_eq!(keepalive.poll(pinged + TIMEOUT), KeepAliveAction::Wait);
        let KeepAliveAction::Ping(second) = keepalive.poll(pinged + Duration::from_secs(31)) else {
            panic!("expected a second ping");
        };
        assert_ne!(first, second);
    }

    #[test]
    fn an_earlier_time_does_not_move_the_clock_back() {
        let start = Instant::now();
        let mut keepalive = KeepAlive::new(start + INTERVAL, INTERVAL, TIMEOUT);
        keepalive.heard(start);
        assert_eq!(keepalive.next_deadline(), Some(start + INTERVAL + INTERVAL));
    }
}
