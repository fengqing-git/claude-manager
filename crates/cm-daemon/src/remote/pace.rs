//! Sending no faster than the relay passes on. A frame the relay drops ends the session it
//! belonged to (the Noise nonces cannot skip one), so the computer keeps below the relay's
//! rate for the whole socket and below its queue for each phone.
//!
//! - The socket: 80 frames and 1.5 MiB a second (the relay takes 100 and 2 MiB), halved for a
//!   minute after the relay reported a frame it dropped.
//! - Each phone: at most 256 KiB handed out and not yet acknowledged (the relay queues 1 MiB
//!   for it). Every 64 KiB the channel gets a ping whose pong, which comes after everything
//!   handed out before it, gives those bytes back.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

const FRAMES_PER_SECOND: f64 = 80.0;
const BYTES_PER_SECOND: f64 = 1.5 * 1024.0 * 1024.0;
const HALVED_FOR: Duration = Duration::from_secs(60);
pub(crate) const WINDOW: u64 = 256 * 1024;
pub(crate) const MARK_EVERY: u64 = 64 * 1024;
/// Pace pings start with this byte; keep-alive pings are eight bytes of a counter.
const MARK: u8 = b'P';

/// The socket's send budget.
pub(crate) struct Budget {
    frames: f64,
    bytes: f64,
    refilled: Instant,
    halved_until: Option<Instant>,
}

impl Budget {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            frames: FRAMES_PER_SECOND,
            bytes: BYTES_PER_SECOND,
            refilled: now,
            halved_until: None,
        }
    }

    fn scale(&self, now: Instant) -> f64 {
        if self.halved_until.is_some_and(|until| now < until) {
            0.5
        } else {
            1.0
        }
    }

    fn refill(&mut self, now: Instant) {
        let scale = self.scale(now);
        let elapsed = now.saturating_duration_since(self.refilled).as_secs_f64();
        self.frames =
            (self.frames + elapsed * FRAMES_PER_SECOND * scale).min(FRAMES_PER_SECOND * scale);
        self.bytes =
            (self.bytes + elapsed * BYTES_PER_SECOND * scale).min(BYTES_PER_SECOND * scale);
        self.refilled = now;
    }

    /// Takes one frame of `len` bytes if the budget holds it.
    pub(crate) fn take(&mut self, len: usize, now: Instant) -> bool {
        self.refill(now);
        // Precision is no concern for a budget of a few megabytes.
        #[allow(clippy::cast_precision_loss)]
        let len = len as f64;
        if self.frames < 1.0 || self.bytes < len.min(BYTES_PER_SECOND * 0.5) {
            return false;
        }
        self.frames -= 1.0;
        self.bytes -= len;
        true
    }

    /// When a frame of `len` bytes fits again.
    pub(crate) fn ready_at(&self, len: usize, now: Instant) -> Instant {
        let scale = self.scale(now);
        #[allow(clippy::cast_precision_loss)]
        let len = (len as f64).min(BYTES_PER_SECOND * 0.5);
        let frames = ((1.0 - self.frames).max(0.0)) / (FRAMES_PER_SECOND * scale);
        let bytes = ((len - self.bytes).max(0.0)) / (BYTES_PER_SECOND * scale);
        now + Duration::from_secs_f64(frames.max(bytes).min(1.0)) + Duration::from_millis(1)
    }

    /// The relay dropped a frame: half the rate for a minute.
    pub(crate) fn halve(&mut self, now: Instant) {
        self.refill(now);
        self.halved_until = Some(now + HALVED_FOR);
        self.frames = self.frames.min(FRAMES_PER_SECOND * 0.5);
        self.bytes = self.bytes.min(BYTES_PER_SECOND * 0.5);
    }

    #[cfg(test)]
    pub(crate) fn is_halved(&self, now: Instant) -> bool {
        self.scale(now) < 1.0
    }
}

/// One phone's bytes in flight.
#[derive(Default)]
pub(crate) struct Window {
    handed: u64,
    acknowledged: u64,
    marked: u64,
    next_mark: u64,
    marks: VecDeque<(u64, u64)>,
}

impl Window {
    pub(crate) fn has_room(&self) -> bool {
        self.handed - self.acknowledged < WINDOW
    }

    /// Counts a frame handed to the relay; returns the payload of a pace ping to queue now.
    pub(crate) fn handed(&mut self, len: usize) -> Option<Vec<u8>> {
        self.handed += u64::try_from(len).unwrap_or(u64::MAX);
        if self.handed - self.marked < MARK_EVERY {
            return None;
        }
        self.marked = self.handed;
        self.next_mark += 1;
        self.marks.push_back((self.next_mark, self.handed));
        let mut payload = vec![MARK];
        payload.extend_from_slice(&self.next_mark.to_be_bytes());
        Some(payload)
    }

    /// A pong arrived; returns whether it was one of this window's.
    pub(crate) fn pong(&mut self, payload: &[u8]) -> bool {
        let Some((&MARK, counter)) = payload.split_first() else {
            return false;
        };
        let Ok(counter) = <[u8; 8]>::try_from(counter) else {
            return false;
        };
        let counter = u64::from_be_bytes(counter);
        while let Some(&(mark, handed)) = self.marks.front() {
            if mark > counter {
                break;
            }
            self.acknowledged = self.acknowledged.max(handed);
            self.marks.pop_front();
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn in_flight(&self) -> u64 {
        self.handed - self.acknowledged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_holds_eighty_frames_a_second() {
        let start = Instant::now();
        let mut budget = Budget::new(start);
        let sent = (0..200).filter(|_| budget.take(100, start)).count();
        assert_eq!(sent, 80);
        let later = start + Duration::from_millis(500);
        assert!(budget.ready_at(100, start) <= start + Duration::from_millis(14));
        let sent = (0..200).filter(|_| budget.take(100, later)).count();
        assert_eq!(sent, 40);
    }

    #[test]
    fn the_budget_holds_one_and_a_half_mebibytes_a_second() {
        let start = Instant::now();
        let mut budget = Budget::new(start);
        let sent = (0..80).filter(|_| budget.take(65_536, start)).count();
        assert_eq!(sent, 24);
    }

    #[test]
    fn a_dropped_frame_halves_the_budget_for_a_minute() {
        let start = Instant::now();
        let mut budget = Budget::new(start);
        budget.halve(start);
        assert!(budget.is_halved(start));
        let second = start + Duration::from_secs(1);
        let sent = (0..200).filter(|_| budget.take(10, second)).count();
        assert_eq!(sent, 40);
        let after = start + HALVED_FOR + Duration::from_secs(1);
        assert!(!budget.is_halved(after));
        let sent = (0..200).filter(|_| budget.take(10, after)).count();
        assert_eq!(sent, 80);
    }

    #[test]
    fn the_window_closes_at_256_kib_and_opens_with_pongs() {
        let mut window = Window::default();
        let mut marks = Vec::new();
        while window.has_room() {
            if let Some(mark) = window.handed(16 * 1024) {
                marks.push(mark);
            }
        }
        assert_eq!(window.in_flight(), WINDOW);
        assert_eq!(marks.len(), 4);
        assert!(!window.pong(&7u64.to_be_bytes()));
        assert!(window.pong(&marks[1]));
        assert_eq!(window.in_flight(), WINDOW - 2 * MARK_EVERY);
        assert!(window.has_room());
        assert!(window.pong(&marks[0]));
        assert_eq!(window.in_flight(), WINDOW - 2 * MARK_EVERY);
        assert!(window.pong(&marks[3]));
        assert_eq!(window.in_flight(), 0);
    }
}
