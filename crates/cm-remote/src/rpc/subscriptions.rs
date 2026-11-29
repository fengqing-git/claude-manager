use std::collections::HashMap;

use crate::channel::{Event, SubscriptionId};

/// The event streams one side follows, each expecting its sequence numbers to count up by one.
#[derive(Default)]
pub struct Subscriptions {
    streams: HashMap<SubscriptionId, Stream>,
}

struct Stream {
    next: u64,
    is_awaiting_resend: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventOrder {
    /// The expected event: hand it to the application.
    Deliver,
    /// Already delivered: drop it.
    Duplicate,
    /// Events went missing. Drop this one and ask the sender to resend from `resend_from`.
    Gap { resend_from: u64 },
    /// Still missing events already asked for: drop this one.
    AwaitingResend,
    /// Not a stream this side follows (any more): drop it.
    Unknown,
}

impl Subscriptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Follows a stream from `next_sequence`, as when subscribing or resubscribing after a
    /// reconnect.
    pub fn track(&mut self, id: SubscriptionId, next_sequence: u64) {
        self.streams.insert(
            id,
            Stream {
                next: next_sequence,
                is_awaiting_resend: false,
            },
        );
    }

    pub fn forget(&mut self, id: SubscriptionId) -> bool {
        self.streams.remove(&id).is_some()
    }

    /// The sequence number this side expects next, which is where a resubscription starts.
    pub fn next_sequence(&self, id: SubscriptionId) -> Option<u64> {
        self.streams.get(&id).map(|stream| stream.next)
    }

    pub fn observe(&mut self, event: &Event) -> EventOrder {
        let Some(stream) = self.streams.get_mut(&event.subscription) else {
            return EventOrder::Unknown;
        };
        if event.sequence < stream.next {
            return EventOrder::Duplicate;
        }
        if event.sequence == stream.next {
            stream.next = stream.next.saturating_add(1);
            stream.is_awaiting_resend = false;
            return EventOrder::Deliver;
        }
        if stream.is_awaiting_resend {
            return EventOrder::AwaitingResend;
        }
        stream.is_awaiting_resend = true;
        EventOrder::Gap {
            resend_from: stream.next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::Body;

    fn event(sequence: u64) -> Event {
        Event {
            subscription: SubscriptionId(1),
            sequence,
            body: Body::default(),
        }
    }

    #[test]
    fn delivers_events_in_order_and_drops_repeats() {
        let mut subscriptions = Subscriptions::new();
        subscriptions.track(SubscriptionId(1), 10);
        assert_eq!(subscriptions.observe(&event(10)), EventOrder::Deliver);
        assert_eq!(subscriptions.observe(&event(11)), EventOrder::Deliver);
        assert_eq!(subscriptions.observe(&event(11)), EventOrder::Duplicate);
        assert_eq!(subscriptions.next_sequence(SubscriptionId(1)), Some(12));
    }

    #[test]
    fn reports_a_gap_once_until_the_resend_arrives() {
        let mut subscriptions = Subscriptions::new();
        subscriptions.track(SubscriptionId(1), 0);
        assert_eq!(subscriptions.observe(&event(0)), EventOrder::Deliver);
        assert_eq!(
            subscriptions.observe(&event(3)),
            EventOrder::Gap { resend_from: 1 }
        );
        assert_eq!(subscriptions.observe(&event(4)), EventOrder::AwaitingResend);
        for sequence in 1..=4 {
            assert_eq!(subscriptions.observe(&event(sequence)), EventOrder::Deliver);
        }
        assert_eq!(
            subscriptions.observe(&event(9)),
            EventOrder::Gap { resend_from: 5 }
        );
    }

    #[test]
    fn events_of_streams_not_followed_are_unknown() {
        let mut subscriptions = Subscriptions::new();
        assert_eq!(subscriptions.observe(&event(0)), EventOrder::Unknown);
        subscriptions.track(SubscriptionId(1), 0);
        assert!(subscriptions.forget(SubscriptionId(1)));
        assert_eq!(subscriptions.observe(&event(0)), EventOrder::Unknown);
        assert!(!subscriptions.forget(SubscriptionId(1)));
    }

    #[test]
    fn resubscribing_resumes_where_delivery_stopped() {
        let mut subscriptions = Subscriptions::new();
        subscriptions.track(SubscriptionId(1), 0);
        subscriptions.observe(&event(0));
        subscriptions.observe(&event(5));
        let resume = subscriptions.next_sequence(SubscriptionId(1)).unwrap();
        subscriptions.track(SubscriptionId(1), resume);
        assert_eq!(subscriptions.observe(&event(1)), EventOrder::Deliver);
    }
}
