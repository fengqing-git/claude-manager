//! One thread's share of a frame: the bands it compressed, and the buffers it keeps for the
//! next frame.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use lz4_flex::block::{CompressTable, compress_into_with_table, get_maximum_output_size};

use crate::canvas::{Layer, view};
use crate::geometry::Rect;
use crate::lz4_join::{Seams, seams};

/// A kept buffer over this size may shrink again.
const KEEP_BYTES: usize = 16 << 20;
/// How many frames a buffer's need is watched before it may shrink: about two seconds of
/// scrolling, so a size the frames keep coming back to is not freed and allocated again.
const TRIM_FRAMES: u32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Band {
    pub rect: Rect,
    /// Part of a rectangle cut in several, so its seams are needed.
    pub is_cut: bool,
}

pub(super) struct Chunk {
    pub band: usize,
    /// In `Worker::out`; `None` when compression failed.
    pub block: Option<Range<usize>>,
    /// Only for bands of a rectangle cut in several.
    pub seams: Option<Seams>,
}

/// The most of a kept buffer that recent frames needed.
#[derive(Debug, Default)]
pub(crate) struct Need {
    peak: usize,
    frames: u32,
}

impl Need {
    pub fn note(&mut self, bytes: usize) {
        self.peak = self.peak.max(bytes);
    }

    /// Once a frame: every `TRIM_FRAMES` frames, a buffer holding more than `KEEP_BYTES` and
    /// more than twice what those frames needed gives the rest back. By its capacity, not its
    /// length: a cleared payload has none, and growing may have reserved twice what is used.
    pub fn trim(&mut self, buffer: &mut Vec<u8>) {
        self.frames += 1;
        if self.frames < TRIM_FRAMES {
            return;
        }
        if buffer.capacity() > KEEP_BYTES && buffer.capacity() / 2 > self.peak {
            buffer.truncate(self.peak);
            buffer.shrink_to(self.peak);
        }
        self.peak = 0;
        self.frames = 0;
    }
}

#[derive(Default)]
pub(super) struct Worker {
    pub scratch: Vec<u8>,
    /// Compressed bands of this frame back to back, up to `used`. Its length only grows, so
    /// it is not cleared again, until `trim` finds it far larger than frames need.
    pub out: Vec<u8>,
    used: usize,
    out_need: Need,
    scratch_need: Need,
    table: CompressTable,
    pub chunks: Vec<Chunk>,
    /// Wall time this thread spent making pixels and compressing them.
    pub prepare_ns: u64,
    pub compress_ns: u64,
    pub started_at: Option<Instant>,
    pub finished_at: Option<Instant>,
}

impl Worker {
    pub fn reset(&mut self) {
        self.used = 0;
        self.chunks.clear();
        self.prepare_ns = 0;
        self.compress_ns = 0;
        self.started_at = None;
        self.finished_at = None;
    }

    /// Compresses bands, taking the next one from `next` until there are none left.
    pub fn run(&mut self, bands: &[Band], layers: &[Layer<'_>], next: &AtomicUsize, timed: bool) {
        if timed {
            self.started_at = Some(Instant::now());
        }
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(band) = bands.get(index) else {
                if timed {
                    self.finished_at = Some(Instant::now());
                }
                return;
            };
            let began = timed.then(Instant::now);
            let pixels = view(band.rect, layers, &mut self.scratch);
            let viewed = timed.then(Instant::now);
            let (at, len) = (pixels.as_ptr() as usize, pixels.len());
            let start = self.used;
            let end = start + get_maximum_output_size(pixels.len());
            if self.out.len() < end {
                self.out.resize(end, 0);
            }
            self.out_need.note(end);
            let written =
                compress_into_with_table(pixels, &mut self.out[start..end], &mut self.table);
            let block = written.ok().map(|len| start..start + len);
            let seams = match &block {
                Some(block) if band.is_cut => seams(&self.out[block.clone()]),
                _ => None,
            };
            if let Some(block) = &block {
                self.used = block.end;
            }
            // Only bands made in the scratch buffer (not read straight from a canvas) need it.
            let scratch = self.scratch.as_ptr_range();
            if (scratch.start as usize..scratch.end as usize).contains(&at) {
                self.scratch_need.note(len);
            }
            self.chunks.push(Chunk {
                band: index,
                block,
                seams,
            });
            if let (Some(began), Some(viewed)) = (began, viewed) {
                let done = Instant::now();
                self.prepare_ns += nanos(viewed - began);
                self.compress_ns += nanos(done - viewed);
            }
        }
    }

    /// After each frame this worker took part in.
    pub fn trim(&mut self) {
        self.out_need.trim(&mut self.out);
        self.scratch_need.trim(&mut self.scratch);
    }

    #[cfg(test)]
    pub fn kept(&self) -> (usize, usize) {
        (self.out.len(), self.scratch.len())
    }
}

fn nanos(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}
