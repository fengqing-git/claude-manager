//! What the person does, on its way to the app and in order. A window's page hands over the
//! points the pointer passed once a frame, several together, and Chromium on Linux goes by when
//! a pointer event arrives, whatever time it carries. So each point is held until it is as far
//! behind the one before as it really was, and what the person did after it waits its turn.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cm_desktop_wire::{PointerPoint, ToGuest};

/// The longest a point is held: the pace of a page that draws 30 frames a second.
const MAX_HOLD: Duration = Duration::from_millis(34);
/// A point this many milliseconds after the one before starts a new way.
const REST: f64 = 100.0;
/// How much longer than its batch needs a point may be held, so that one that comes a little
/// early still keeps its pace.
const EASE: f64 = 4.0;
/// Where in its frame a batch starts drifts by as many milliseconds as lie between two points of
/// an ordinary mouse. Points held that much longer still are not behind.
const DRIFT: f64 = 8.0;
/// Points that are behind go by faster, at most this much, until they are held no longer than
/// their batch needs.
const CATCH_UP: f64 = 0.75;

#[derive(Debug, Default)]
pub(crate) struct InputQueue {
    waiting: VecDeque<(Instant, ToGuest)>,
    /// The newest point taken in, and when it is due.
    last: Option<(PointerPoint, Instant)>,
    /// Points are held too long, as after a page that hung, and are catching up.
    is_behind: bool,
}

impl InputQueue {
    /// Whether a message is something the person did, whose order counts; others never wait.
    pub fn is_input(message: &ToGuest) -> bool {
        matches!(
            message,
            ToGuest::PointerMotion { .. }
                | ToGuest::PointerLeave { .. }
                | ToGuest::PointerButton { .. }
                | ToGuest::Scroll { .. }
                | ToGuest::Key { .. }
                | ToGuest::KeyboardFocus { .. }
                | ToGuest::Preedit { .. }
                | ToGuest::Commit { .. }
                | ToGuest::DragEnter { .. }
                | ToGuest::DragMotion { .. }
                | ToGuest::DragLeave { .. }
                | ToGuest::DragDrop { .. }
        )
    }

    /// Takes in a message that came `now`. A motion comes out again as one for each of its
    /// points.
    pub fn push(&mut self, message: ToGuest, now: Instant) {
        let ToGuest::PointerMotion {
            id,
            x,
            y,
            time: Some(time),
            trail: mut points,
        } = message
        else {
            self.waiting.push_back((now, message));
            return;
        };
        points.push(PointerPoint { x, y, time });
        for (due, point) in self.pace(&points, now).into_iter().zip(&points) {
            let motion = ToGuest::PointerMotion {
                id,
                x: point.x,
                y: point.y,
                time: None,
                trail: Vec::new(),
            };
            self.waiting.push_back((due, motion));
        }
    }

    /// The next message whose time has come.
    pub fn pop(&mut self, now: Instant) -> Option<ToGuest> {
        if self.next_due()? > now {
            return None;
        }
        self.waiting.pop_front().map(|(_, message)| message)
    }

    /// When the next message is due.
    pub fn next_due(&self) -> Option<Instant> {
        self.waiting.front().map(|(due, _)| *due)
    }

    /// When points that came together are due.
    fn pace(&mut self, points: &[PointerPoint], now: Instant) -> Vec<Instant> {
        let (Some(first), Some(newest)) = (points.first(), points.last()) else {
            return Vec::new();
        };
        // A press or a scroll where the pointer rests: there is no way to keep pace on.
        if let ([point], Some((last, due))) = (points, self.last)
            && (last.x, last.y) == (point.x, point.y)
        {
            self.last = Some((*point, due.max(now)));
            return vec![now];
        }
        let before = self.last.filter(|(last, due)| {
            let gap = first.time - last.time;
            (0.0..=REST).contains(&gap) && *due + milliseconds(gap) > now
        });
        // Without a point before that it must not catch up with, the first goes out at once.
        let (from, start) = before.map_or((first.time, now), |(last, due)| (last.time, due));
        // Finite whatever the clock says: an endless way at no speed would take no number of
        // milliseconds.
        let since = |time: f64, point: &PointerPoint| (point.time - time).clamp(0.0, f64::MAX);
        let whole = since(from, newest);
        let held = since(first.time, newest) + EASE;
        let hold = (start + milliseconds(whole)).saturating_duration_since(now);
        // Catching up on mere drift would leave no point for when the next batch comes late.
        let drift = if self.is_behind {
            0.0
        } else {
            since(from, first).min(DRIFT)
        };
        self.is_behind = hold > milliseconds(held + drift);
        let fits = |until: Instant| {
            until.saturating_duration_since(start).as_secs_f64() * 1000.0 / whole.max(1e-3)
        };
        let pace = if self.is_behind {
            fits(now + milliseconds(held)).clamp(CATCH_UP, 1.0)
        } else {
            1.0
        };
        let speed = pace.min(fits(now + MAX_HOLD));
        let mut due = start;
        let dues = points
            .iter()
            .map(|point| {
                due = due.max(start + milliseconds(since(from, point) * speed));
                due
            })
            .collect();
        self.last = Some((*newest, due));
        dues
    }
}

/// Of a time either side of what a page's clock can say, no more than what counts.
fn milliseconds(milliseconds: f64) -> Duration {
    Duration::from_secs_f64(milliseconds.clamp(0.0, 1000.0) / 1000.0)
}

#[cfg(test)]
#[path = "input_queue_tests.rs"]
mod tests;
