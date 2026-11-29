//! How many session requests the computer takes before decrypting them. The relay can replay a
//! phone's request as often as it likes, and every one costs a Diffie-Hellman exchange, so
//! each source device gets one per two seconds with a burst of five and twenty a minute, and
//! the devices that are not paired phones share sixty a minute. A paired phone's own device
//! never waits on that share: whatever the member's other devices send, it keeps its own
//! twenty. Excess requests get no answer at all.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_remote::DeviceId;
use tokio::time::Instant;

const REFILL: Duration = Duration::from_secs(2);
const BURST: u32 = 5;
const PER_DEVICE_MINUTE: usize = 20;
const PER_COMPUTER_MINUTE: usize = 60;
const MINUTE: Duration = Duration::from_secs(60);
/// The member has at most ten devices connected; more sources than this are forgotten oldest
/// first.
const MAX_SOURCES: usize = 32;

struct Source {
    tokens: u32,
    refilled: Instant,
    taken: VecDeque<Instant>,
}

#[derive(Default)]
pub(crate) struct SessionLimits {
    sources: HashMap<DeviceId, Source>,
    taken: VecDeque<Instant>,
    /// Refused since the last report, for one log line a minute.
    refused: u32,
    reported: Option<Instant>,
}

impl SessionLimits {
    /// Counts one request from `device`, a paired phone's when `is_paired`, unless a limit is
    /// reached.
    pub(crate) fn admit(&mut self, device: DeviceId, is_paired: bool, now: Instant) -> bool {
        prune(&mut self.taken, now);
        if !is_paired && self.taken.len() >= PER_COMPUTER_MINUTE {
            return self.refuse(now);
        }
        if !self.sources.contains_key(&device) && self.sources.len() >= MAX_SOURCES {
            let oldest = self
                .sources
                .iter()
                .min_by_key(|(_, source)| source.refilled)
                .map(|(device, _)| *device);
            if let Some(oldest) = oldest {
                self.sources.remove(&oldest);
            }
        }
        let source = self.sources.entry(device).or_insert(Source {
            tokens: BURST,
            refilled: now,
            taken: VecDeque::new(),
        });
        let elapsed = now.saturating_duration_since(source.refilled);
        let earned = u32::try_from(elapsed.as_millis() / REFILL.as_millis()).unwrap_or(u32::MAX);
        if earned > 0 {
            source.tokens = source.tokens.saturating_add(earned).min(BURST);
            source.refilled += REFILL * earned.min(BURST);
            if source.tokens == BURST {
                source.refilled = now;
            }
        }
        prune(&mut source.taken, now);
        if source.tokens == 0 || source.taken.len() >= PER_DEVICE_MINUTE {
            return self.refuse(now);
        }
        source.tokens -= 1;
        source.taken.push_back(now);
        if !is_paired {
            self.taken.push_back(now);
        }
        true
    }

    fn refuse(&mut self, now: Instant) -> bool {
        self.refused = self.refused.saturating_add(1);
        let is_due = self
            .reported
            .is_none_or(|reported| now.saturating_duration_since(reported) >= MINUTE);
        if is_due {
            tracing::info!(
                refused = self.refused,
                "phone session requests over their limit went unanswered"
            );
            self.refused = 0;
            self.reported = Some(now);
        }
        false
    }
}

fn prune(taken: &mut VecDeque<Instant>, now: Instant) {
    while taken
        .front()
        .is_some_and(|at| now.saturating_duration_since(*at) >= MINUTE)
    {
        taken.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; 16])
    }

    #[test]
    fn a_device_gets_a_burst_of_five_then_one_every_two_seconds() {
        let start = Instant::now();
        let mut limits = SessionLimits::default();
        for _ in 0..5 {
            assert!(limits.admit(device(1), false, start));
        }
        assert!(!limits.admit(device(1), false, start));
        assert!(!limits.admit(device(1), false, start + Duration::from_millis(1999)));
        assert!(limits.admit(device(1), false, start + Duration::from_secs(2)));
        assert!(!limits.admit(device(1), false, start + Duration::from_secs(3)));
        assert!(limits.admit(device(2), false, start));
    }

    #[test]
    fn a_device_gets_twenty_a_minute() {
        let start = Instant::now();
        let mut limits = SessionLimits::default();
        let admitted = (0..60)
            .filter(|second| limits.admit(device(1), false, start + Duration::from_secs(*second)))
            .count();
        assert_eq!(admitted, 20);
        assert!(limits.admit(device(1), false, start + Duration::from_secs(70)));
    }

    #[test]
    fn the_computer_gets_sixty_a_minute_from_all_devices() {
        let start = Instant::now();
        let mut limits = SessionLimits::default();
        let admitted = (0..20u8)
            .flat_map(|source| (0..5).map(move |_| source))
            .filter(|source| limits.admit(device(*source), false, start))
            .count();
        assert_eq!(admitted, 60);
        assert!(limits.admit(device(99), false, start + MINUTE));
    }

    #[test]
    fn other_devices_cannot_use_up_a_paired_phones_share() {
        let start = Instant::now();
        let mut limits = SessionLimits::default();
        let flood = (10..40u8)
            .flat_map(|source| (0..5).map(move |_| source))
            .filter(|source| limits.admit(device(*source), false, start))
            .count();
        assert_eq!(flood, 60);
        assert!(!limits.admit(device(50), false, start));
        for _ in 0..5 {
            assert!(limits.admit(device(1), true, start));
        }
        assert!(
            !limits.admit(device(1), true, start),
            "its own burst still holds"
        );
    }
}
