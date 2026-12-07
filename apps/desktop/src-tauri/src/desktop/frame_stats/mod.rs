//! How smoothly each desktop window's frames go, for the app log and bug reports
//! (`docs/claude-desktop.md`〈順暢度統計〉). Per frame of a surface:
//!
//! - `turn`: from this computer answering a frame to the arrival of the frame that answer made
//!   room for (inside a burst; with two frames on their way, the one after next): Linux
//!   drawing and packing it, and both trips over the account's channel;
//! - `shell`: arrived until handed to the page's channel; `page`: handed until the page
//!   answered (the channel, unpacking and uploading, the answer); `work`: the page's own part;
//! - `paint`: the page's answer until it drew the frame, as the page reports with its next
//!   answer; `drawn`: arrived until drawn (`shell` + `page` + `paint`);
//! - `input`: the person's press, key, text or scroll until the next frame of that window was
//!   drawn.
//!
//! Everything is counted as frames come and go, nothing runs while a window is idle, and a
//! window's line goes to the log every 30 s of activity, when it closes and when the session
//! ends.

mod histogram;
mod window;

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_desktop_wire::WindowId;
use tokio::time::Instant;

use self::window::{BURST_GAP, WindowStats};
use super::scale::Scale;

/// What the page measured of a frame it answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) struct PageTiming {
    /// From the frame reaching the page to its answer: unpacking and uploading.
    pub(in crate::desktop) work: Duration,
    /// The page's previous frame of the surface, as (serial, from its answer until it was
    /// drawn); the time is `None` when this frame replaced it first. Answers may cross on their
    /// way here, so the serial says which frame it was.
    pub(in crate::desktop) paint: Option<(u64, Option<Duration>)>,
}

/// Frames of a surface on their way at once, at most; more are not counted.
const MAX_ON_THEIR_WAY: usize = 4;
/// An input with no frame this long after it got no visible answer; it is not paired with a
/// later frame.
const INPUT_ANSWER: Duration = Duration::from_secs(1);

/// A frame of a surface, from its arrival until the page answers it.
#[derive(Debug, Clone, Copy)]
struct OnItsWay {
    serial: u64,
    arrived: Instant,
    handed: Option<Instant>,
    /// The earliest input it may show.
    input: Option<Instant>,
}

/// A frame the page answered; the page tells when it drew it with its next answer.
#[derive(Debug, Clone, Copy)]
struct Answered {
    serial: u64,
    to_answer: Duration,
    input: Option<Instant>,
    answered: Instant,
}

#[derive(Debug)]
struct Surface {
    toplevel: WindowId,
    last_arrival: Option<Instant>,
    /// When this computer answered frames whose room Linux has not used yet, oldest first.
    released: VecDeque<Instant>,
    /// In arrival order, which is also the order they are handed over and answered.
    on_their_way: VecDeque<OnItsWay>,
    /// Answered frames whose paint the page has not told yet, oldest first.
    answered: VecDeque<Answered>,
}

#[derive(Debug)]
struct Toplevel {
    stats: WindowStats,
    /// The person's earliest input since the window's last frame arrived.
    input: Option<Instant>,
}

#[derive(Debug, Default)]
pub(in crate::desktop) struct FrameStats {
    toplevels: HashMap<WindowId, Toplevel>,
    surfaces: HashMap<WindowId, Surface>,
}

impl FrameStats {
    /// A frame of `id` (in `toplevel`) reached this computer and goes to the page.
    /// `size` is the toplevel's buffer (scale, width, height) for a frame of the toplevel.
    pub(in crate::desktop) fn arrived(
        &mut self,
        toplevel: WindowId,
        (id, serial): (WindowId, u64),
        (bytes, pixels): (usize, u64),
        size: Option<(Scale, u32, u32)>,
        now: Instant,
    ) {
        let top = self.toplevels.entry(toplevel).or_insert_with(|| Toplevel {
            stats: WindowStats::new(now),
            input: None,
        });
        let surface = self.surfaces.entry(id).or_insert_with(|| Surface {
            toplevel,
            last_arrival: None,
            released: VecDeque::new(),
            on_their_way: VecDeque::new(),
            answered: VecDeque::new(),
        });
        let gap = surface
            .last_arrival
            .map(|last| now.saturating_duration_since(last));
        surface.last_arrival = Some(now);
        if let Some(turn) = surface
            .released
            .pop_front()
            .map(|released| now.saturating_duration_since(released))
            .filter(|turn| *turn < BURST_GAP)
        {
            top.stats.turn.record(turn);
        }
        if surface.on_their_way.len() == MAX_ON_THEIR_WAY {
            surface.on_their_way.pop_front();
        }
        let input = match top.input.take() {
            Some(input) if now.saturating_duration_since(input) > INPUT_ANSWER => {
                top.stats.unanswered();
                None
            }
            input => input,
        };
        surface.on_their_way.push_back(OnItsWay {
            serial,
            arrived: now,
            handed: None,
            input,
        });
        top.stats.arrived(bytes, pixels, size, gap);
        if top.stats.is_due(now) {
            log(toplevel, &mut top.stats, now);
        }
    }

    /// The next frame of `id` went into its page's channel.
    pub(in crate::desktop) fn handed(&mut self, id: WindowId, now: Instant) {
        let Some(surface) = self.surfaces.get_mut(&id) else {
            return;
        };
        let Some(frame) = surface
            .on_their_way
            .iter_mut()
            .find(|frame| frame.handed.is_none())
        else {
            return;
        };
        frame.handed = Some(now);
        if let Some(top) = self.toplevels.get_mut(&surface.toplevel) {
            top.stats
                .shell
                .record(now.saturating_duration_since(frame.arrived));
        }
    }

    /// The page answered the frame `serial` of `id`, and Linux may send another.
    pub(in crate::desktop) fn answered(
        &mut self,
        (id, serial): (WindowId, u64),
        page: Option<PageTiming>,
        now: Instant,
    ) {
        let Some(surface) = self.surfaces.get_mut(&id) else {
            return;
        };
        if surface.released.len() < MAX_ON_THEIR_WAY {
            surface.released.push_back(now);
        }
        let Some(top) = self.toplevels.get_mut(&surface.toplevel) else {
            return;
        };
        let stats = &mut top.stats;
        let mut frame = surface
            .on_their_way
            .iter()
            .position(|frame| frame.serial == serial)
            .and_then(|index| surface.on_their_way.remove(index));
        let earlier = page
            .and_then(|page| page.paint)
            .and_then(|(painted, paint)| {
                let index = surface
                    .answered
                    .iter()
                    .position(|answered| answered.serial == painted)?;
                // Older ones the page will not tell about any more.
                let earlier = surface.answered.drain(..=index).next_back()?;
                Some((earlier, paint))
            });
        if let Some((earlier, paint)) = earlier {
            match paint {
                Some(paint) => {
                    stats.paint.record(paint);
                    stats.drawn.record(earlier.to_answer + paint);
                    if let Some(input) = earlier.input {
                        let latency = earlier.answered.saturating_duration_since(input) + paint;
                        stats.input.record(latency);
                    }
                }
                None => {
                    stats.superseded();
                    // What the earlier frame would have shown, this one shows.
                    if let Some(frame) = frame.as_mut() {
                        frame.input = earliest(frame.input, earlier.input);
                    }
                }
            }
        }
        let Some(frame) = frame else {
            return;
        };
        if let Some(handed) = frame.handed {
            stats.page.record(now.saturating_duration_since(handed));
        }
        if let Some(page) = page {
            stats.work.record(page.work);
        }
        if surface.answered.len() == MAX_ON_THEIR_WAY {
            surface.answered.pop_front();
        }
        surface.answered.push_back(Answered {
            serial,
            to_answer: now.saturating_duration_since(frame.arrived),
            input: frame.input,
            answered: now,
        });
    }

    /// The person pressed, typed or scrolled in the toplevel's page.
    pub(in crate::desktop) fn input(&mut self, toplevel: WindowId, now: Instant) {
        if let Some(top) = self.toplevels.get_mut(&toplevel) {
            top.input.get_or_insert(now);
        }
    }

    /// The surface's frame went unanswered by its page (it reloads, closed, or nobody shows
    /// it): its times so far mean nothing.
    pub(in crate::desktop) fn released(&mut self, id: WindowId) {
        if let Some(surface) = self.surfaces.get_mut(&id) {
            surface.released.clear();
            surface.on_their_way.clear();
            surface.answered.clear();
        }
    }

    /// The surface is gone; a toplevel's last line goes to the log.
    pub(in crate::desktop) fn closed(&mut self, id: WindowId, now: Instant) {
        self.surfaces.remove(&id);
        if let Some(mut top) = self.toplevels.remove(&id) {
            self.surfaces.retain(|_, surface| surface.toplevel != id);
            log(id, &mut top.stats, now);
        }
    }

    /// The session ends: every window's last line goes to the log.
    pub(in crate::desktop) fn finish(&mut self, now: Instant) {
        let mut toplevels: Vec<_> = self.toplevels.drain().collect();
        toplevels.sort_by_key(|(id, _)| *id);
        for (id, mut top) in toplevels {
            log(id, &mut top.stats, now);
        }
        self.surfaces.clear();
    }
}

fn earliest(left: Option<Instant>, right: Option<Instant>) -> Option<Instant> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

/// Writes the window's line, if it has frames, and starts its next period.
fn log(window: WindowId, stats: &mut WindowStats, now: Instant) {
    if !stats.is_empty() {
        let line = stats.summary(window, now);
        tracing::info!("desktop frame stats {line}");
    }
    *stats = WindowStats::new(now);
}

#[cfg(test)]
mod tests;
