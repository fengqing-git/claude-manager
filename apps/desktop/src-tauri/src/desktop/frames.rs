//! Frames on their way to a window's page. Linux has at most `MAX_FRAMES_IN_FLIGHT` frames of
//! a surface unanswered (this computer's hello says so), so each surface has that many here
//! at most, oldest first: held while its page is not listening yet, or shown and waiting for
//! the page to draw them. Each is answered once.
//!
//! A frame reaches the page as one ArrayBuffer, `[u32 LE header length][JSON header][payload]`,
//! the payload exactly as Linux sent it. What is held or on its way, in all surfaces, is capped:
//! a session beyond that is broken.

use std::collections::{HashMap, HashSet, VecDeque};

use cm_desktop_wire::{FrameRect, MAX_FRAMES_IN_FLIGHT, WindowId};
use serde::Serialize;
use tokio::time::Instant;

use super::scale::Scale;

/// Frames held for pages still loading, or sent and not yet drawn, in all: 256 MiB for each
/// frame a surface may have waiting.
const MAX_PENDING_BYTES: usize = (256 << 20) * MAX_FRAMES_IN_FLIGHT as usize;
const TOO_MUCH: &str = "too many frames waiting to be drawn";

#[derive(Serialize)]
struct Header<'a> {
    id: WindowId,
    serial: u64,
    scale: Scale,
    width: u32,
    height: u32,
    rects: &'a [FrameRect],
}

/// One frame as the page receives it.
pub(super) struct Packed {
    pub(super) id: WindowId,
    pub(super) serial: u64,
    pub(super) bytes: Vec<u8>,
}

pub(super) fn pack(
    id: WindowId,
    serial: u64,
    (scale, width, height): (Scale, u32, u32),
    rects: &[FrameRect],
    payload: &[u8],
) -> Packed {
    let header = Header {
        id,
        serial,
        scale,
        width,
        height,
        rects,
    };
    let json = serde_json::to_vec(&header).expect("a frame header of numbers always encodes");
    let length = u32::try_from(json.len()).expect("at most 256 rectangles keep the header small");
    let mut bytes = Vec::with_capacity(4 + json.len() + payload.len());
    bytes.extend_from_slice(&length.to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(payload);
    Packed { id, serial, bytes }
}

/// Each rectangle's block starts with the size it unpacks to, which must be the rectangle's;
/// the page can then size its buffers from the header alone.
pub(super) fn check_blocks(rects: &[FrameRect], payload: &[u8]) -> Result<(), &'static str> {
    let mut offset = 0usize;
    for rect in rects {
        let len = rect.len as usize;
        let block = payload
            .get(offset..offset + len)
            .ok_or("frame blocks overrun the payload")?;
        let prefix = block.get(..4).ok_or("frame block without its size")?;
        let mut word = [0; 4];
        word.copy_from_slice(prefix);
        let expected = u64::from(rect.width) * u64::from(rect.height) * 4;
        if u64::from(u32::from_le_bytes(word)) != expected {
            return Err("frame block of the wrong size");
        }
        offset += len;
    }
    Ok(())
}

enum Slot {
    Held(Packed),
    Shown {
        serial: u64,
        sent_at: Instant,
        bytes: usize,
    },
}

#[derive(Default)]
pub(super) struct Frames {
    slots: HashMap<WindowId, VecDeque<Slot>>,
    /// Surfaces of a reloaded page, whose texture starts empty: frames that cover only part
    /// of them are answered unshown until a whole one comes.
    needs_whole: HashSet<WindowId>,
    pending_bytes: usize,
}

impl Frames {
    /// Whether `id` already has as many frames here as Linux may leave unanswered.
    pub(super) fn is_full(&self, id: WindowId) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|slots| slots.len() >= MAX_FRAMES_IN_FLIGHT as usize)
    }

    pub(super) fn hold(&mut self, frame: Packed) -> Result<(), &'static str> {
        self.count(frame.bytes.len())?;
        self.slots
            .entry(frame.id)
            .or_default()
            .push_back(Slot::Held(frame));
        Ok(())
    }

    fn count(&mut self, bytes: usize) -> Result<(), &'static str> {
        self.pending_bytes += bytes;
        if self.pending_bytes > MAX_PENDING_BYTES {
            return Err(TOO_MUCH);
        }
        Ok(())
    }

    /// The held frames of `id`, oldest first, now on their way to the page.
    pub(super) fn take_held(&mut self, id: WindowId) -> Vec<Packed> {
        let Some(slots) = self.slots.remove(&id) else {
            return Vec::new();
        };
        let (mut held, mut shown) = (Vec::new(), VecDeque::new());
        for slot in slots {
            match slot {
                Slot::Held(frame) => {
                    self.pending_bytes -= frame.bytes.len();
                    held.push(frame);
                }
                slot => shown.push_back(slot),
            }
        }
        if !shown.is_empty() {
            self.slots.insert(id, shown);
        }
        held
    }

    pub(super) fn shown(
        &mut self,
        id: WindowId,
        serial: u64,
        bytes: usize,
        now: Instant,
    ) -> Result<(), &'static str> {
        self.count(bytes)?;
        let sent_at = now;
        self.slots.entry(id).or_default().push_back(Slot::Shown {
            serial,
            sent_at,
            bytes,
        });
        Ok(())
    }

    /// The page drew the frame; false for any frame not on its way.
    pub(super) fn drawn(&mut self, id: WindowId, serial: u64, now: Instant) -> bool {
        let Some(slots) = self.slots.get_mut(&id) else {
            return false;
        };
        let Some(index) = slots
            .iter()
            .position(|slot| matches!(slot, Slot::Shown { serial: shown, .. } if *shown == serial))
        else {
            return false;
        };
        let Some(Slot::Shown { sent_at, bytes, .. }) = slots.remove(index) else {
            return false;
        };
        if slots.is_empty() {
            self.slots.remove(&id);
        }
        let round_trip = now.saturating_duration_since(sent_at);
        tracing::debug!(
            window = id,
            serial,
            bytes,
            round_trip_us = round_trip.as_micros(),
            "a desktop frame was drawn"
        );
        self.pending_bytes -= bytes;
        true
    }

    /// `id`'s page starts over: show nothing of it until a whole frame.
    pub(super) fn wait_for_whole(&mut self, id: WindowId) {
        self.needs_whole.insert(id);
    }

    /// Whether a frame of `id` covering `rects` of its `width` × `height` buffer should be
    /// shown; one covering it all ends the wait.
    pub(super) fn takes(
        &mut self,
        id: WindowId,
        width: u32,
        height: u32,
        rects: &[FrameRect],
    ) -> bool {
        if !self.needs_whole.contains(&id) {
            return true;
        }
        let is_whole = rects
            .iter()
            .any(|rect| (rect.x, rect.y, rect.width, rect.height) == (0, 0, width, height));
        if is_whole {
            self.needs_whole.remove(&id);
        }
        is_whole
    }

    /// Lets go of whatever frames `id` has, drawn or not; their serials, oldest first, for
    /// answering Linux.
    pub(super) fn release(&mut self, id: WindowId) -> Vec<u64> {
        self.needs_whole.remove(&id);
        let Some(slots) = self.slots.remove(&id) else {
            return Vec::new();
        };
        slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Held(frame) => {
                    self.pending_bytes -= frame.bytes.len();
                    frame.serial
                }
                Slot::Shown { serial, bytes, .. } => {
                    self.pending_bytes -= bytes;
                    serial
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use cm_desktop_wire::pack_rect;

    use super::*;

    fn rect(width: u32, height: u32, len: usize) -> FrameRect {
        FrameRect {
            x: 0,
            y: 0,
            width,
            height,
            len: u32::try_from(len).unwrap(),
        }
    }

    fn header(packed: &Packed) -> serde_json::Value {
        let length = u32::from_le_bytes(packed.bytes[..4].try_into().unwrap()) as usize;
        serde_json::from_slice(&packed.bytes[4..4 + length]).unwrap()
    }

    #[test]
    fn packs_the_header_length_the_header_and_the_payload() {
        let block = pack_rect(&[7; 2 * 2 * 4]);
        let rects = [rect(2, 2, block.len())];
        let packed = pack(5, 9, (Scale::of_frame(2, None), 4, 4), &rects, &block);
        let length = u32::from_le_bytes(packed.bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(
            header(&packed),
            serde_json::json!({"id": 5, "serial": 9, "scale": 2, "width": 4, "height": 4,
                "rects": [{"x": 0, "y": 0, "width": 2, "height": 2, "len": block.len()}]})
        );
        assert_eq!(&packed.bytes[4 + length..], &block[..]);
    }

    #[test]
    fn tells_the_page_an_exact_scale_as_a_fraction() {
        let block = pack_rect(&[7; 2 * 2 * 4]);
        let rects = [rect(2, 2, block.len())];
        for (scale_120, scale) in [(150, 1.25), (180, 1.5), (210, 1.75), (140, 140.0 / 120.0)] {
            let exact = Scale::of_frame(2, Some(scale_120));
            let packed = pack(5, 9, (exact, 4, 4), &rects, &block);
            assert_eq!(
                header(&packed)["scale"].as_f64(),
                Some(scale),
                "{scale_120}"
            );
        }
        let packed = pack(5, 9, (Scale::of_frame(2, None), 4, 4), &rects, &block);
        assert_eq!(
            header(&packed)["scale"].as_u64(),
            Some(2),
            "whole, as before"
        );
    }

    #[test]
    fn checks_each_blocks_size_against_its_rectangle() {
        let first = pack_rect(&[1; 3 * 2 * 4]);
        let second = pack_rect(&[2; 4]);
        let payload = [first.clone(), second.clone()].concat();
        let rects = [rect(3, 2, first.len()), rect(1, 1, second.len())];
        assert!(check_blocks(&rects, &payload).is_ok());
        let wrong = [rect(3, 3, first.len()), rect(1, 1, second.len())];
        assert!(check_blocks(&wrong, &payload).is_err());
        assert!(check_blocks(&[rect(1, 1, 2)], &[0, 0]).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn answers_only_the_frames_on_their_way() {
        let mut frames = Frames::default();
        frames.shown(1, 4, 100, Instant::now()).unwrap();
        assert!(!frames.is_full(1));
        frames.shown(1, 5, 100, Instant::now()).unwrap();
        assert!(frames.is_full(1), "two may wait at once");
        assert!(!frames.drawn(1, 3, Instant::now()));
        assert!(!frames.drawn(2, 4, Instant::now()));
        assert!(frames.drawn(1, 4, Instant::now()));
        assert!(!frames.is_full(1));
        assert!(!frames.drawn(1, 4, Instant::now()), "answered once");
        assert!(frames.drawn(1, 5, Instant::now()));
        assert!(frames.release(1).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn holds_frames_in_order_and_releases_every_one() {
        let packed = |serial| Packed {
            id: 1,
            serial,
            bytes: vec![0; 10],
        };
        let mut frames = Frames::default();
        frames.hold(packed(1)).unwrap();
        frames.hold(packed(2)).unwrap();
        assert!(frames.is_full(1));
        let held: Vec<u64> = frames
            .take_held(1)
            .iter()
            .map(|frame| frame.serial)
            .collect();
        assert_eq!(held, [1, 2]);
        assert!(!frames.is_full(1));
        assert_eq!(frames.pending_bytes, 0);
        frames.shown(1, 1, 10, Instant::now()).unwrap();
        frames.hold(packed(2)).unwrap();
        assert_eq!(frames.take_held(1).len(), 1, "only the held one");
        frames.shown(1, 2, 10, Instant::now()).unwrap();
        assert_eq!(frames.release(1), [1, 2]);
        assert_eq!(frames.pending_bytes, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn caps_what_is_held_or_on_its_way_in_all() {
        let mut frames = Frames::default();
        let half = MAX_PENDING_BYTES / 2 + 1;
        let big = |id| Packed {
            id,
            serial: 1,
            bytes: vec![0; half],
        };
        frames.hold(big(1)).unwrap();
        assert_eq!(frames.release(1), [1]);
        frames.hold(big(1)).unwrap();
        assert!(frames.hold(big(2)).is_err(), "held");

        let mut frames = Frames::default();
        frames.shown(1, 1, half, Instant::now()).unwrap();
        assert!(
            frames.shown(2, 1, half, Instant::now()).is_err(),
            "on its way"
        );
        let mut frames = Frames::default();
        frames.shown(1, 1, half, Instant::now()).unwrap();
        assert!(frames.drawn(1, 1, Instant::now()));
        frames.shown(2, 1, half, Instant::now()).unwrap();
        assert!(frames.hold(big(3)).is_err(), "held and on its way together");
    }
}
