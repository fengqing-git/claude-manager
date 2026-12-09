//! One toplevel's frames since its last summary, and the summary line itself: rates, sizes and
//! times only, never what the window shows or is called.

use std::fmt::Write as _;
use std::time::Duration;

use tokio::time::Instant;

use super::histogram::Histogram;
use crate::desktop::scale::Scale;

/// Frames closer together than this belong to one burst of drawing; a longer gap is the app
/// resting (a blinking caret, the person reading).
pub(super) const BURST_GAP: Duration = Duration::from_millis(250);
/// Two refreshes at 60 Hz: a gap longer than this inside a burst is a visible stutter.
pub(super) const LATE_GAP: Duration = Duration::from_millis(33);
/// A summary goes out after this long, once something happened in it.
const PERIOD: Duration = Duration::from_secs(30);
/// Bursts adding up to less than this are not worth a line of their own yet.
const MIN_BUSY: Duration = Duration::from_secs(1);
/// However quiet the window was, a summary goes out after this long.
const LONG_PERIOD: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
pub(super) struct WindowStats {
    started: Instant,
    frames: u32,
    bytes: u64,
    /// Changed pixels, in buffer pixels.
    pixels: u64,
    busy: Duration,
    late: u32,
    superseded: u32,
    unanswered: u32,
    /// The toplevel's last buffer: scale, width, height.
    size: Option<(Scale, u32, u32)>,
    pub(super) gap: Histogram,
    pub(super) turn: Histogram,
    pub(super) shell: Histogram,
    pub(super) page: Histogram,
    pub(super) work: Histogram,
    pub(super) paint: Histogram,
    pub(super) drawn: Histogram,
    pub(super) input: Histogram,
}

impl WindowStats {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            started: now,
            frames: 0,
            bytes: 0,
            pixels: 0,
            busy: Duration::ZERO,
            late: 0,
            superseded: 0,
            unanswered: 0,
            size: None,
            gap: Histogram::default(),
            turn: Histogram::default(),
            shell: Histogram::default(),
            page: Histogram::default(),
            work: Histogram::default(),
            paint: Histogram::default(),
            drawn: Histogram::default(),
            input: Histogram::default(),
        }
    }

    /// A frame reached this computer, `gap` after the surface's last one.
    pub(super) fn arrived(
        &mut self,
        bytes: usize,
        pixels: u64,
        size: Option<(Scale, u32, u32)>,
        gap: Option<Duration>,
    ) {
        self.frames = self.frames.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes as u64);
        self.pixels = self.pixels.saturating_add(pixels);
        if size.is_some() {
            self.size = size;
        }
        if let Some(gap) = gap.filter(|gap| *gap < BURST_GAP) {
            self.busy += gap;
            self.gap.record(gap);
            if gap > LATE_GAP {
                self.late = self.late.saturating_add(1);
            }
        }
    }

    /// A frame was replaced by the next before the page drew it.
    pub(super) fn superseded(&mut self) {
        self.superseded = self.superseded.saturating_add(1);
    }

    /// An input no frame followed within a second.
    pub(super) fn unanswered(&mut self) {
        self.unanswered = self.unanswered.saturating_add(1);
    }

    pub(super) fn is_due(&self, now: Instant) -> bool {
        let age = now.saturating_duration_since(self.started);
        (age >= PERIOD && self.busy >= MIN_BUSY) || (age >= LONG_PERIOD && self.frames > 0)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.frames == 0
    }

    /// The summary line: counts, then each time as its median and 95th percentile in
    /// milliseconds ("-" without samples).
    pub(super) fn summary(&self, window: u32, now: Instant) -> String {
        let seconds = now.saturating_duration_since(self.started).as_secs_f64();
        let frames = f64::from(self.frames.max(1));
        let busy = self.busy.as_secs_f64();
        let fps = if busy > 0.0 {
            f64::from(self.gap.count()) / busy
        } else {
            0.0
        };
        let mut line = format!(
            "window={window} secs={seconds:.0} frames={} busy={busy:.1}s fps={fps:.1} kib={:.0} mpx={:.2}",
            self.frames,
            self.bytes as f64 / frames / 1024.0,
            self.pixels as f64 / frames / 1e6,
        );
        if let Some((scale, width, height)) = self.size {
            let _ = write!(line, " size={width}x{height}@{scale}");
        }
        let _ = write!(
            line,
            " late={} superseded={} inputs={} unanswered={}",
            self.late,
            self.superseded,
            self.input.count(),
            self.unanswered
        );
        for (name, histogram) in [
            ("gap", &self.gap),
            ("turn", &self.turn),
            ("shell", &self.shell),
            ("page", &self.page),
            ("work", &self.work),
            ("paint", &self.paint),
            ("drawn", &self.drawn),
            ("input", &self.input),
        ] {
            let _ = write!(line, " {name}={}", percentiles(histogram));
        }
        line
    }
}

fn percentiles(histogram: &Histogram) -> String {
    match (histogram.quantile(0.5), histogram.quantile(0.95)) {
        (Some(median), Some(high)) => format!("{}/{}", ms(median), ms(high)),
        _ => "-".to_owned(),
    }
}

fn ms(value: Duration) -> String {
    format!("{:.1}", value.as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn counts_only_gaps_inside_bursts() {
        let mut stats = WindowStats::new(Instant::now());
        stats.arrived(1024, 100, None, None);
        stats.arrived(1024, 100, None, Some(Duration::from_millis(16)));
        stats.arrived(1024, 100, None, Some(Duration::from_millis(40)));
        stats.arrived(1024, 100, None, Some(Duration::from_millis(500)));
        assert_eq!(stats.gap.count(), 2);
        assert_eq!(stats.busy, Duration::from_millis(56));
        assert_eq!(stats.late, 1);
        assert_eq!(stats.frames, 4);
    }

    #[tokio::test(start_paused = true)]
    async fn is_due_after_a_busy_period_or_a_long_quiet_one() {
        let start = Instant::now();
        let mut stats = WindowStats::new(start);
        stats.arrived(1, 1, None, None);
        assert!(!stats.is_due(start + PERIOD));
        for _ in 0..80 {
            stats.arrived(1, 1, None, Some(Duration::from_millis(16)));
        }
        assert!(!stats.is_due(start + Duration::from_secs(29)));
        assert!(stats.is_due(start + PERIOD));

        let mut quiet = WindowStats::new(start);
        assert!(!quiet.is_due(start + LONG_PERIOD));
        quiet.arrived(1, 1, None, Some(Duration::from_millis(500)));
        assert!(!quiet.is_due(start + PERIOD));
        assert!(quiet.is_due(start + LONG_PERIOD));
    }

    #[tokio::test(start_paused = true)]
    async fn summarises_rates_sizes_and_percentiles() {
        let start = Instant::now();
        let mut stats = WindowStats::new(start);
        stats.arrived(
            2048,
            2_000_000,
            Some((Scale::of_frame(2, None), 2400, 1600)),
            None,
        );
        for _ in 0..60 {
            stats.arrived(2048, 2_000_000, None, Some(Duration::from_micros(16_667)));
            stats.turn.record(Duration::from_millis(8));
        }
        stats.superseded();
        let line = stats.summary(3, start + Duration::from_secs(30));
        assert!(
            line.starts_with(
                "window=3 secs=30 frames=61 busy=1.0s fps=60.0 kib=2 mpx=2.00 size=2400x1600@2 \
                 late=0 superseded=1 inputs=0 unanswered=0 gap=16.9/16.9 turn=8.1/8.1 shell=- "
            ),
            "{line}"
        );
        assert!(line.ends_with(" input=-"), "{line}");
    }
}
