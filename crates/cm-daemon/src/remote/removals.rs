//! Phones that signed in to the member with this computer's QR code and never paired: the
//! person refused, cancelled or let the request run out, two requests clashed, the phone gave
//! up, or its pairing was never confirmed. Each holds one of the member's phone places at the
//! server and can read the member's device list, so the server is asked to remove it, again
//! after a pause while it can't, until it has (docs/daemon-chat/remote.md, 〈配對流程〉).
//!
//! Only a phone that was not among the member's devices when the QR code was made counts: one
//! the member had before, such as a phone paired with another of their computers that scanned
//! this code too, is never removed here.

use std::collections::HashSet;
use std::time::Duration;

use cm_remote::DeviceId;
use tokio::time::Instant;

use super::server::{MAX_LISTED_DEVICES, MemberDevice};

const FIRST_RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(60 * 60);

/// The member's devices when a QR code was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    devices: HashSet<DeviceId>,
    /// The list may be cut short, so a device missing from it may be an old one.
    is_complete: bool,
}

impl Known {
    pub(crate) fn listed(devices: &[MemberDevice]) -> Self {
        Self {
            devices: devices
                .iter()
                .filter_map(|device| DeviceId::parse(&device.id).ok())
                .collect(),
            is_complete: devices.len() < MAX_LISTED_DEVICES,
        }
    }

    /// Whether `device` joined the member after the list was taken.
    pub(crate) fn is_new(&self, device: DeviceId) -> bool {
        self.is_complete && !self.devices.contains(&device)
    }
}

/// One phone the server is asked to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    pub(crate) device: DeviceId,
    /// The member it signed in to; another member's are dropped.
    pub(crate) user: String,
    pub(crate) attempts: u32,
    pub(crate) next: Instant,
}

/// What became of one try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The server removed it, or no longer had it.
    Removed,
    /// The server lists it as something other than a phone: it is never removed here.
    NotAPhone,
    /// The server could not be asked, or refused for now; `wait` when it said how long.
    Failed { wait: Option<Duration> },
}

/// The waiting removals, oldest first, with at most one try under way.
#[derive(Debug, Default)]
pub(crate) struct Removals {
    pending: Vec<Pending>,
    trying: Option<DeviceId>,
}

impl Removals {
    pub(crate) fn restore(pending: Vec<Pending>) -> Self {
        Self {
            pending,
            trying: None,
        }
    }

    pub(crate) fn contains(&self, device: DeviceId) -> bool {
        self.pending.iter().any(|pending| pending.device == device)
    }

    /// Waits to be tried now; false when it waits already.
    pub(crate) fn add(&mut self, device: DeviceId, user: &str, now: Instant) -> bool {
        if self.contains(device) {
            return false;
        }
        self.pending.push(Pending {
            device,
            user: user.to_owned(),
            attempts: 0,
            next: now,
        });
        true
    }

    /// The device to try now, if one is due and none is being tried; it counts as being tried
    /// until [`Removals::finish`].
    pub(crate) fn start_due(&mut self, now: Instant) -> Option<DeviceId> {
        if self.trying.is_some() {
            return None;
        }
        let due = self
            .pending
            .iter()
            .find(|pending| pending.next <= now)?
            .device;
        self.trying = Some(due);
        Some(due)
    }

    /// Records how a try went; returns the attempts so far when it is still waiting.
    pub(crate) fn finish(
        &mut self,
        device: DeviceId,
        outcome: Outcome,
        now: Instant,
    ) -> Option<u32> {
        if self.trying == Some(device) {
            self.trying = None;
        }
        let index = self
            .pending
            .iter()
            .position(|pending| pending.device == device)?;
        match outcome {
            Outcome::Removed | Outcome::NotAPhone => {
                self.pending.remove(index);
                None
            }
            Outcome::Failed { wait } => {
                let pending = &mut self.pending[index];
                pending.attempts = pending.attempts.saturating_add(1);
                let pause = wait
                    .unwrap_or_else(|| backoff(pending.attempts))
                    .clamp(FIRST_RETRY, LONGEST_RETRY);
                pending.next = now + pause;
                Some(pending.attempts)
            }
        }
    }

    /// Forgets `device`, as when it paired after all.
    pub(crate) fn forget(&mut self, device: DeviceId) -> bool {
        let before = self.pending.len();
        self.pending.retain(|pending| pending.device != device);
        before != self.pending.len()
    }

    /// Drops what is not for `user`, or everything without one; returns what went.
    pub(crate) fn retain_user(&mut self, user: Option<&str>) -> Vec<DeviceId> {
        let (kept, dropped): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|pending| Some(pending.user.as_str()) == user);
        self.pending = kept;
        if self.trying.is_some_and(|trying| !self.contains(trying)) {
            self.trying = None;
        }
        dropped.into_iter().map(|pending| pending.device).collect()
    }

    /// When the next try is due; none while one is under way.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        if self.trying.is_some() {
            return None;
        }
        self.pending.iter().map(|pending| pending.next).min()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

/// 30 seconds, doubling with each failed try, up to an hour.
fn backoff(attempts: u32) -> Duration {
    FIRST_RETRY
        .saturating_mul(1 << attempts.saturating_sub(1).min(8))
        .min(LONGEST_RETRY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; 16])
    }

    fn listed(ids: &[DeviceId]) -> Vec<MemberDevice> {
        ids.iter()
            .map(|id| MemberDevice {
                id: id.to_string(),
                kind: Some("phone".to_owned()),
                signed_in: true,
            })
            .collect()
    }

    #[test]
    fn only_a_device_the_member_did_not_have_is_new() {
        let known = Known::listed(&listed(&[device(1), device(2)]));
        assert!(!known.is_new(device(1)));
        assert!(known.is_new(device(3)));
        // A list the server may have cut short proves nothing.
        let long: Vec<DeviceId> = (0..MAX_LISTED_DEVICES)
            .map(|index| DeviceId::from_bytes([u8::try_from(index % 250).unwrap(); 16]))
            .collect();
        assert!(!Known::listed(&listed(&long)).is_new(device(251)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_try_waits_longer_each_time_and_a_removed_one_goes() {
        let mut removals = Removals::default();
        let now = Instant::now();
        assert!(removals.add(device(1), "zoe", now));
        assert!(!removals.add(device(1), "zoe", now));
        assert_eq!(removals.start_due(now), Some(device(1)));
        // One try at a time.
        assert!(removals.add(device(2), "zoe", now));
        assert_eq!(removals.start_due(now), None);
        assert_eq!(removals.next_deadline(), None);
        let failed = Outcome::Failed { wait: None };
        assert_eq!(removals.finish(device(1), failed, now), Some(1));
        assert_eq!(removals.start_due(now), Some(device(2)));
        assert_eq!(removals.finish(device(2), Outcome::Removed, now), None);
        assert_eq!(removals.next_deadline(), Some(now + FIRST_RETRY));
        assert_eq!(removals.start_due(now + FIRST_RETRY), Some(device(1)));
        assert_eq!(removals.finish(device(1), failed, now), Some(2));
        assert_eq!(removals.next_deadline(), Some(now + 2 * FIRST_RETRY));
        // The server's own wait, within bounds.
        assert_eq!(removals.start_due(now + 2 * FIRST_RETRY), Some(device(1)));
        let asked = Outcome::Failed {
            wait: Some(Duration::from_secs(5 * 60 * 60)),
        };
        removals.finish(device(1), asked, now);
        assert_eq!(removals.next_deadline(), Some(now + LONGEST_RETRY));
        assert_eq!(backoff(40), LONGEST_RETRY);
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_paired_or_another_member_s_is_forgotten() {
        let mut removals = Removals::default();
        let now = Instant::now();
        removals.add(device(1), "zoe", now);
        removals.add(device(2), "mika", now);
        assert_eq!(removals.start_due(now), Some(device(1)));
        assert_eq!(removals.retain_user(Some("mika")), vec![device(1)]);
        // The try under way was for a device that went.
        assert_eq!(removals.start_due(now), Some(device(2)));
        assert!(removals.forget(device(2)));
        assert!(removals.is_empty());
        assert_eq!(removals.finish(device(2), Outcome::Removed, now), None);
    }
}
