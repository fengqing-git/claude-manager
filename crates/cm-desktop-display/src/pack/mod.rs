//! A frame's rectangles as LZ4 blocks. A large frame is cut into bands of whole rows that
//! several threads compress side by side (the caller and parked helpers, `pool`); each
//! rectangle's bands are then joined back into one block (`lz4_join`), so the wire still
//! carries one block per rectangle. Every buffer is kept for the next frame.

mod pool;
mod worker;

use std::num::NonZero;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use self::pool::{Job, Pool};
#[cfg(target_os = "linux")]
pub(crate) use self::worker::Need;
use self::worker::{Band, Chunk, Worker};
use crate::canvas::{Layer, Shared, view};
use crate::geometry::Rect;
use crate::lz4_join::join;

const PIXEL: usize = 4;
/// At most this many threads compress one frame, the calling one included.
const MAX_THREADS: usize = 4;
/// Frames with fewer bytes are compressed on the calling thread alone: waking the helpers
/// takes about 0.1 ms in Linux, more than they would save.
const PARALLEL_BYTES: usize = 1 << 20;
/// No band is cut smaller than this: each one starts its compression without history.
const MIN_BAND_BYTES: usize = 128 << 10;
/// Bands per thread, so a band that compresses slowly or a thread that wakes late does not
/// hold up the frame.
const BANDS_PER_THREAD: usize = 4;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub threads: usize,
    pub parallel_bytes: usize,
    pub min_band_bytes: usize,
}

impl Limits {
    /// Up to four threads on the vCPUs Linux has.
    pub fn for_this_machine() -> Self {
        let threads = std::thread::available_parallelism().map_or(1, NonZero::get);
        Self {
            threads: threads.min(MAX_THREADS),
            parallel_bytes: PARALLEL_BYTES,
            min_band_bytes: MIN_BAND_BYTES,
        }
    }
}

/// Where a frame's time went, in microseconds of wall time.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PackTimes {
    /// The whole call.
    pub total_us: u64,
    /// The part of it spent making pixels (composing, copying rows) rather than compressing,
    /// shared out by how long the threads spent on each.
    pub prepare_us: u64,
    /// How long the threads spent on each, added up.
    pub prepare_busy_us: u64,
    pub compress_busy_us: u64,
    /// The longest any thread worked, and how late the last one started.
    pub busy_max_us: u64,
    pub late_start_us: u64,
    /// Joining the bands back into one block per rectangle.
    pub join_us: u64,
    pub bands: usize,
    pub threads: usize,
}

pub(crate) struct Packed<'a> {
    /// Each rectangle's block length, in order.
    pub lens: &'a [u32],
    /// Unpacked bytes of all rectangles.
    pub raw: usize,
    pub times: PackTimes,
}

pub(crate) struct Packer {
    limits: Limits,
    /// The calling thread's own share.
    own: Worker,
    /// Started at the first frame large enough to share.
    pool: Option<Pool>,
    bands: Vec<Band>,
    /// The bands of each rectangle.
    spans: Vec<Range<usize>>,
    /// The worker (0 for the caller's, then the helpers') and chunk holding each band.
    found: Vec<Option<(usize, usize)>>,
    lens: Vec<u32>,
}

impl Packer {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            own: Worker::default(),
            pool: None,
            bands: Vec::new(),
            spans: Vec::new(),
            found: Vec::new(),
            lens: Vec::new(),
        }
    }

    /// Appends each rectangle's block to `payload` (the size prefix and LZ4, as
    /// `cm_desktop_wire::pack_rect` writes them) with `layers` drawn as `canvas::view` draws
    /// them. `timed` measures where the time goes.
    pub fn pack(
        &mut self,
        rects: &[Rect],
        layers: &[Layer<'_>],
        payload: &mut Vec<u8>,
        timed: bool,
    ) -> Packed<'_> {
        let started = Instant::now();
        let threads = self.plan(rects);
        self.own.reset();
        let mut helpers = Vec::new();
        if threads > 1 {
            let pool = self
                .pool
                .get_or_insert_with(|| Pool::new(self.limits.threads.max(1) - 1));
            let job = Arc::new(Job::new(
                self.bands.clone(),
                layers.iter().map(Shared::from).collect(),
                timed,
            ));
            pool.start(&job, threads - 1);
            self.own.run(&job.bands, layers, &job.next, timed);
            helpers = pool.finish();
        } else {
            self.own
                .run(&self.bands, layers, &AtomicUsize::new(0), timed);
        }
        let compressed = started.elapsed();
        let joining = Instant::now();
        let workers: Vec<Option<&Worker>> = std::iter::once(Some(&self.own))
            .chain(helpers.iter().map(|slot| slot.worker.as_ref()))
            .collect();
        self.found.clear();
        self.found.resize(self.bands.len(), None);
        for (index, worker) in workers.iter().enumerate() {
            for (chunk_index, chunk) in worker
                .iter()
                .flat_map(|worker| worker.chunks.iter().enumerate())
            {
                if let Some(found) = self.found.get_mut(chunk.band) {
                    *found = Some((index, chunk_index));
                }
            }
        }
        self.lens.clear();
        let mut raw = 0;
        for (rect, span) in rects.iter().zip(&self.spans) {
            let start = payload.len();
            let bytes = rect_bytes(rect);
            raw += bytes;
            payload.extend_from_slice(&u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes());
            if !put(&workers, &self.found, span.clone(), payload) {
                // Only a failed band lands here: the rectangle in one piece, as before.
                payload.truncate(start);
                let mut scratch = Vec::new();
                let pixels = view(*rect, layers, &mut scratch);
                payload.extend_from_slice(&cm_desktop_wire::pack_rect(pixels));
            }
            self.lens
                .push(u32::try_from(payload.len() - start).unwrap_or(u32::MAX));
        }
        let joined = joining.elapsed();
        let mut times = PackTimes {
            bands: self.bands.len(),
            threads: workers.len(),
            ..PackTimes::default()
        };
        if timed {
            let used = || workers.iter().flatten();
            let since = |at: Option<Instant>| at.map_or(0, |at| micros(at - started));
            times.busy_max_us = used()
                .filter_map(|worker| Some(micros(worker.finished_at? - worker.started_at?)))
                .max()
                .unwrap_or(0);
            times.late_start_us = used()
                .map(|worker| since(worker.started_at))
                .max()
                .unwrap_or(0);
            times.join_us = micros(joined);
            let prepare: u64 = used().map(|worker| worker.prepare_ns).sum();
            let compress: u64 = used().map(|worker| worker.compress_ns).sum();
            let busy = (prepare + compress).max(1);
            let wall = u64::try_from(compressed.as_nanos()).unwrap_or(u64::MAX);
            times.total_us = micros(started.elapsed());
            times.prepare_us =
                (u128::from(wall) * u128::from(prepare) / u128::from(busy) / 1000) as u64;
            times.prepare_busy_us = prepare / 1000;
            times.compress_busy_us = compress / 1000;
        }
        drop(workers);
        drop(helpers);
        self.own.trim();
        Packed {
            lens: &self.lens,
            raw,
            times,
        }
    }

    /// Cuts big frames into bands; returns how many threads compress them.
    fn plan(&mut self, rects: &[Rect]) -> usize {
        self.bands.clear();
        self.spans.clear();
        let total: usize = rects.iter().map(rect_bytes).sum();
        let threads = self.limits.threads.max(1);
        let is_parallel = threads > 1 && total >= self.limits.parallel_bytes;
        let band_bytes = if is_parallel {
            total
                .div_ceil(threads * BANDS_PER_THREAD)
                .max(self.limits.min_band_bytes)
        } else {
            usize::MAX
        };
        for rect in rects {
            let start = self.bands.len();
            let row = (rect.width.max(0) as usize * PIXEL).max(1);
            let rows = band_bytes.div_ceil(row).max(1);
            let height = rect.height.max(0) as usize;
            let is_cut = height > rows;
            let mut top = 0;
            loop {
                let band_height = rows.min(height - top);
                self.bands.push(Band {
                    rect: Rect::new(rect.x, rect.y + top as i32, rect.width, band_height as i32),
                    is_cut,
                });
                top += band_height;
                if top >= height {
                    break;
                }
            }
            self.spans.push(start..self.bands.len());
        }
        if is_parallel {
            threads.min(self.bands.len())
        } else {
            1
        }
    }

    #[cfg(test)]
    fn kept(&self) -> (usize, usize) {
        self.own.kept()
    }

    #[cfg(test)]
    fn set_min_band(&mut self, bytes: usize) {
        self.limits.min_band_bytes = bytes;
    }

    #[cfg(test)]
    fn helpers(&self) -> usize {
        self.pool.as_ref().map_or(0, Pool::len)
    }
}

/// Appends the block of the bands in `span`, joined when there are several.
fn put(
    workers: &[Option<&Worker>],
    found: &[Option<(usize, usize)>],
    span: Range<usize>,
    payload: &mut Vec<u8>,
) -> bool {
    let block = |band: usize| {
        let (worker, chunk) = found.get(band).copied().flatten()?;
        let worker = (*workers.get(worker)?)?;
        let chunk = worker.chunks.get(chunk)?;
        Some((worker.out.get(chunk.block.clone()?)?, chunk))
    };
    if span.len() == 1 {
        let Some((bytes, _)) = block(span.start) else {
            return false;
        };
        payload.extend_from_slice(bytes);
        return true;
    }
    let mut parts = Vec::with_capacity(span.len());
    for band in span {
        let Some((
            bytes,
            Chunk {
                seams: Some(seams), ..
            },
        )) = block(band)
        else {
            return false;
        };
        parts.push((bytes, seams));
    }
    join(&parts, payload);
    true
}

fn rect_bytes(rect: &Rect) -> usize {
    rect.width.max(0) as usize * rect.height.max(0) as usize * PIXEL
}

fn micros(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
