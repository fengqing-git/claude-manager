//! Fewer resizes for a terminal the daemon reads (stage2.md, 畫面信任 2).

use std::time::Duration;

use cm_proto::TtySize;
use tokio::sync::watch;
use tokio::time::Instant;

/// A viewer's resize waits this long for the next one, so that dragging a window resizes once.
pub(crate) const RESIZE_QUIET: Duration = Duration::from_millis(150);
/// A resize waits at most this long for the screen operation under way.
pub(crate) const RESIZE_HOLD: Duration = Duration::from_secs(3);

/// Fewer resizes for a terminal the daemon reads (stage2.md, 畫面信任 2): each waits until none
/// followed for [`RESIZE_QUIET`], and while the runner reads the screen for a mode switch, an
/// image or a dialog, until it is done or [`RESIZE_HOLD`] passed since the first.
pub(crate) struct ResizePace {
    pub(super) hold: watch::Receiver<bool>,
    /// The size asked for last, when it may go, and when the first one waiting came.
    pub(super) waiting: Option<(TtySize, Instant, Instant)>,
}

impl ResizePace {
    pub(crate) fn ask(&mut self, size: TtySize) {
        let now = Instant::now();
        let first = self.waiting.map_or(now, |(_, _, first)| first);
        self.waiting = Some((size, now + RESIZE_QUIET, first));
    }

    /// Resolves with the size once it may go; never while none waits.
    pub(crate) async fn due(&mut self) -> TtySize {
        let Some((size, quiet, first)) = self.waiting else {
            return std::future::pending().await;
        };
        tokio::time::sleep_until(quiet).await;
        let limit = first + RESIZE_HOLD;
        while *self.hold.borrow_and_update() && Instant::now() < limit {
            tokio::select! {
                changed = self.hold.changed() => if changed.is_err() { break },
                () = tokio::time::sleep_until(limit) => {}
            }
        }
        self.waiting = None;
        size
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tap;
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_resize_waits_for_the_next_and_for_the_screen_at_most_a_while() {
        let size = |cols| TtySize { cols, rows: 30 };
        let tap = Tap::default();
        let mut pace = tap.resize_pace();
        let started = Instant::now();
        pace.ask(size(80));
        tokio::time::advance(Duration::from_millis(100)).await;
        pace.ask(size(90));
        assert_eq!(pace.due().await, size(90));
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(250),
            "one, once quiet"
        );

        tap.hold_resizes(true);
        let started = Instant::now();
        pace.ask(size(100));
        assert_eq!(pace.due().await, size(100));
        assert_eq!(started.elapsed(), RESIZE_HOLD, "held, at most this long");

        let started = Instant::now();
        pace.ask(size(110));
        let release = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tap.hold_resizes(false);
        };
        let (due, ()) = tokio::join!(pace.due(), release);
        assert_eq!(due, size(110));
        assert_eq!(
            started.elapsed(),
            Duration::from_secs(1),
            "until the screen is read"
        );
    }
}
