//! Frames on the writer thread: compressed there (with the packer's helpers) so the
//! compositor never waits for them, then written in the order they were sent.

use std::io::Write;

use cm_desktop_wire::WindowId;

use crate::canvas::{Layer, Shared};
use crate::frame::{FramePlan, encode_frame_header};
use crate::geometry::Rect;
use crate::linux::host::FromHost;
use crate::pack::{Limits, Need, Packer};
use crate::timing;

/// A frame to compress and write. Its layers share the surfaces' pixels until then: a commit
/// meanwhile copies them first, so the frame shows what it was given.
pub(crate) struct FrameJob {
    pub plan: FramePlan,
    pub layers: Vec<Shared>,
    /// Only when timing.
    pub log: Option<FrameLog>,
}

pub(crate) struct FrameLog {
    pub queued_at: u64,
    /// Gathering the layers, on the compositor's thread.
    pub collect_us: u64,
    pub app_us: Option<u64>,
    pub commits: u32,
    /// This window's frames in flight with this one.
    pub in_flight: usize,
}

/// A frame that could not be encoded: its window may send these rectangles again.
pub(crate) struct Unsent {
    pub id: WindowId,
    pub serial: u64,
    /// Scale (120ths), width and height of the frame.
    pub size: (u32, u32, u32),
    pub rects: Vec<Rect>,
}

pub(super) struct FrameWriter {
    packer: Packer,
    payload: Vec<u8>,
    payload_need: Need,
    has_reported_unsent: bool,
}

impl FrameWriter {
    pub fn new() -> Self {
        Self {
            packer: Packer::new(Limits::for_this_machine()),
            payload: Vec::new(),
            payload_need: Need::default(),
            has_reported_unsent: false,
        }
    }

    pub fn write(
        &mut self,
        job: FrameJob,
        out: &mut impl Write,
        events: &calloop::channel::Sender<FromHost>,
    ) -> std::io::Result<()> {
        let FrameJob { plan, layers, log } = job;
        let began = log.as_ref().map(|_| timing::now_us());
        self.payload.clear();
        let views: Vec<Layer<'_>> = layers.iter().map(Shared::layer).collect();
        let packed = self
            .packer
            .pack(&plan.rects, &views, &mut self.payload, log.is_some());
        let (raw, times) = (packed.raw, packed.times);
        let header = encode_frame_header(&plan, packed.lens, self.payload.len());
        // The surfaces' pixels are theirs alone again before the frame is written.
        drop(views);
        drop(layers);
        self.payload_need.note(self.payload.len());
        let header = match header {
            Ok(header) => header,
            Err(error) => {
                // The window sends it again in smaller frames; once is enough to say so.
                if !self.has_reported_unsent {
                    self.has_reported_unsent = true;
                    let _ = writeln!(
                        std::io::stderr(),
                        "cm-desktop-display: a frame too large to send goes in smaller ones: {error}"
                    );
                }
                let _ = events.send(FromHost::Unsent(Unsent {
                    id: plan.id,
                    serial: plan.serial,
                    size: (plan.scale_120(), plan.width, plan.height),
                    rects: plan.rects,
                }));
                // Over the message limit: not a size to keep.
                self.payload = Vec::new();
                return Ok(());
            }
        };
        let mut encode_us = 0;
        if let (Some(log), Some(began)) = (&log, began) {
            // Composing and compressing run together on several threads: each gets its share
            // of the time by how long the threads spent on it, so the two still add up.
            let total = timing::now_us().saturating_sub(began);
            let prepare = times.prepare_us.min(total);
            encode_us = total - prepare;
            let area: i64 = plan.rects.iter().map(Rect::area).sum();
            timing::line(format_args!(
                "send w={} s={} compose_us={} rects={} area={area} full={} app_us={} commits={} scale={} pack_us={} bands={} threads={} prepare_busy_us={} lz4_busy_us={} busy_max_us={} late_start_us={} join_us={} wait_us={} in_flight={}",
                plan.id,
                plan.serial,
                log.collect_us + prepare,
                plan.rects.len(),
                u64::from(plan.width) * u64::from(plan.height),
                log.app_us.map_or(-1, |us| us as i64),
                log.commits,
                plan.scale_shown(),
                times.total_us,
                times.bands,
                times.threads,
                times.prepare_busy_us,
                times.compress_busy_us,
                times.busy_max_us,
                times.late_start_us,
                times.join_us,
                began.saturating_sub(log.queued_at),
                log.in_flight,
            ));
        }
        let started = log.as_ref().map(|_| timing::now_us());
        let written = out
            .write_all(&header)
            .and_then(|()| out.write_all(&self.payload))
            .and_then(|()| out.flush());
        if let (Some(started), Ok(())) = (started, &written) {
            timing::line(format_args!(
                "wrote w={} s={} raw={raw} wire={} encode_us={encode_us} write_us={}",
                plan.id,
                plan.serial,
                header.len() + self.payload.len(),
                timing::now_us().saturating_sub(started)
            ));
        }
        self.payload_need.trim(&mut self.payload);
        written
    }
}
