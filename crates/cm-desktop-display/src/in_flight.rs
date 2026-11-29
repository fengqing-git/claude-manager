//! A window's frames on their way to this computer (sent, not answered yet), and whether its
//! app may draw the next one before the last is answered.
//!
//! Drawing ahead only helps an app that waits for this computer: its frames come slower than
//! the screen and the round trip is a large part of why. An app on time draws later when told
//! early (it waits for its next refresh), so drawing ahead starts only after a few such
//! frames, and stops when the app goes idle, when answers come fast again, or after a while
//! to look again.

use std::time::{Duration, Instant};

/// Frames slower than the screen by a quarter (in quarters of its interval) miss its refresh.
const SLOW_QUARTERS: u32 = 5;
/// The round trip is "a large part" of a frame when it is at least a quarter of it.
const ROUND_TRIP_SHARE: u32 = 4;
/// Frames in a row that wait for this computer before drawing ahead starts.
const LATENCY_FRAMES: u32 = 3;
/// An app that draws nothing this many refresh intervals after it may has gone idle.
const IDLE_REFRESHES: u32 = 4;
/// Answers in a row faster than a quarter of a refresh interval end drawing ahead.
const FAST_ANSWERS: u32 = 8;
/// Frames drawn ahead before looking again whether the app needs it.
const PROBE_FRAMES: u32 = 120;

/// The frames-in-flight limit for a window, from what this computer's hello offers (a hello
/// from before it offers 1): never 0, never more than this program can do.
pub(crate) fn limit_from_hello(offered: u32) -> usize {
    offered.clamp(1, cm_desktop_wire::MAX_FRAMES_IN_FLIGHT) as usize
}

#[derive(Debug, Default, Clone)]
pub(crate) struct InFlight {
    /// Oldest first, with when each went.
    sent: Vec<(u64, Instant)>,
    last_sent: Option<Instant>,
    /// When the app last got its frame callbacks, and its first damage after that.
    released_at: Option<Instant>,
    first_damage: Option<Instant>,
    /// Send to answer, smoothed.
    round_trip: Option<Duration>,
    latency_run: u32,
    fast_run: u32,
    ahead_frames: u32,
    draws_ahead: bool,
}

impl InFlight {
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sent.len()
    }

    /// Whether another frame may go while `limit` may be in flight (at least one).
    pub fn has_room(&self, limit: usize) -> bool {
        self.sent.len() < limit.max(1)
    }

    /// The app may draw: its frame callbacks went out.
    pub fn released(&mut self, now: Instant) {
        self.released_at = Some(now);
        self.first_damage = None;
    }

    /// The app drew something new.
    pub fn damaged(&mut self, now: Instant) {
        self.first_damage.get_or_insert(now);
    }

    /// A frame went out at `now`, on a screen refreshing every `refresh`.
    pub fn sent(&mut self, serial: u64, now: Instant, refresh: Duration) {
        let period = self
            .last_sent
            .map(|last| now.saturating_duration_since(last));
        // How long the app took to draw once it could; 0 when it had drawn already.
        let drawing = match (self.released_at, self.first_damage) {
            (Some(released), Some(damage)) => Some(damage.saturating_duration_since(released)),
            _ => None,
        };
        self.sent.push((serial, now));
        self.last_sent = Some(now);
        self.first_damage = None;
        if drawing.is_some_and(|drawing| drawing > refresh * IDLE_REFRESHES) {
            // Idle while it could draw: whatever comes now starts afresh.
            self.stop_drawing_ahead();
            return;
        }
        if self.draws_ahead {
            self.ahead_frames = self.ahead_frames.saturating_add(1);
            if self.ahead_frames >= PROBE_FRAMES {
                self.stop_drawing_ahead();
            }
            return;
        }
        let is_prompt = drawing.is_some_and(|drawing| drawing * 4 <= refresh * SLOW_QUARTERS);
        let waits_for_us = match (period, self.round_trip) {
            (Some(period), Some(round_trip)) => {
                period * 4 > refresh * SLOW_QUARTERS && round_trip * ROUND_TRIP_SHARE >= period
            }
            _ => false,
        };
        if is_prompt && waits_for_us {
            self.latency_run = self.latency_run.saturating_add(1);
            if self.latency_run >= LATENCY_FRAMES {
                self.draws_ahead = true;
                self.ahead_frames = 0;
                self.fast_run = 0;
            }
        } else {
            self.latency_run = 0;
        }
    }

    /// Whether the app may draw its next frame now, ahead of this computer's answer.
    pub fn may_draw_ahead(&self, limit: usize) -> bool {
        self.draws_ahead && self.has_room(limit)
    }

    /// The answer for `serial` at `now`; false when it is not in flight (answered already, or
    /// sent before the window was forgotten).
    pub fn answered(&mut self, serial: u64, now: Instant, refresh: Duration) -> bool {
        let Some(index) = self.sent.iter().position(|(sent, _)| *sent == serial) else {
            return false;
        };
        let (_, sent_at) = self.sent.remove(index);
        let sample = now.saturating_duration_since(sent_at);
        let round_trip = match self.round_trip {
            Some(smoothed) => (smoothed * 3 + sample) / 4,
            None => sample,
        };
        self.round_trip = Some(round_trip);
        if sample * 4 < refresh {
            self.fast_run = self.fast_run.saturating_add(1);
            if self.fast_run >= FAST_ANSWERS {
                self.stop_drawing_ahead();
            }
        } else {
            self.fast_run = 0;
        }
        true
    }

    /// The window was forgotten: nothing it sent before counts.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn stop_drawing_ahead(&mut self) {
        self.draws_ahead = false;
        self.latency_run = 0;
        self.fast_run = 0;
        self.ahead_frames = 0;
    }
}

#[cfg(test)]
mod tests;
