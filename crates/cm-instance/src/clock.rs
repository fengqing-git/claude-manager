//! Host sleep detection and the guest clock.
//!
//! macOS's monotonic clock (what `Instant` uses) stops while the Mac sleeps
//! and the wall clock does not, so a sampling interval whose wall-clock delta
//! exceeds its monotonic delta spans a sleep. The guest has no such notion:
//! its clock simply falls behind and is pushed forward on resume.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::broadcast;
use tokio::task::JoinHandle;

const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
const SLEEP_THRESHOLD: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostResumed {
    /// Wall-clock time that passed while the monotonic clock stood still.
    pub slept: Duration,
}

/// Samples the clocks every 5 s; one per daemon, shared by every runtime.
#[derive(Clone)]
pub struct HostClockWatch {
    sender: broadcast::Sender<HostResumed>,
    _task: Arc<AbortOnDrop>,
}

impl std::fmt::Debug for HostClockWatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostClockWatch")
            .finish_non_exhaustive()
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl HostClockWatch {
    /// Must be called inside a Tokio runtime.
    pub fn start() -> Self {
        let (sender, _) = broadcast::channel(8);
        let task = tokio::spawn(sample(sender.clone()));
        Self {
            sender,
            _task: Arc::new(AbortOnDrop(task)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HostResumed> {
        self.sender.subscribe()
    }
}

async fn sample(sender: broadcast::Sender<HostResumed>) {
    let mut previous = (SystemTime::now(), Instant::now());
    loop {
        tokio::time::sleep(SAMPLE_INTERVAL).await;
        let now = (SystemTime::now(), Instant::now());
        if let Some(slept) = sleep_between(previous, now) {
            tracing::info!(slept_s = slept.as_secs(), "the Mac woke from sleep");
            // Nobody listening is fine.
            let _ = sender.send(HostResumed { slept });
        }
        previous = now;
    }
}

/// The sleep hidden in one sampling interval, if it is long enough to matter.
fn sleep_between(
    (wall_before, mono_before): (SystemTime, Instant),
    (wall_after, mono_after): (SystemTime, Instant),
) -> Option<Duration> {
    // A wall clock set backwards is a time change, not a sleep.
    let wall = wall_after.duration_since(wall_before).ok()?;
    let mono = mono_after.saturating_duration_since(mono_before);
    wall.checked_sub(mono).filter(|gap| *gap > SLEEP_THRESHOLD)
}

/// Root script that sets the guest clock to `now` (UTC, nanoseconds).
pub(crate) fn set_clock_script(now: SystemTime) -> String {
    let since_epoch = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    format!(
        "date -u -s @{}.{:09} >/dev/null\n",
        since_epoch.as_secs(),
        since_epoch.subsec_nanos()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_wall_time_that_the_monotonic_clock_missed() {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let mono = Instant::now();
        let after_sleep = (
            wall + Duration::from_secs(65),
            mono + Duration::from_secs(5),
        );
        assert_eq!(
            sleep_between((wall, mono), after_sleep),
            Some(Duration::from_secs(60))
        );
    }

    #[test]
    fn ignores_jitter_and_clocks_set_backwards() {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let mono = Instant::now();
        let jitter = (wall + Duration::from_secs(7), mono + Duration::from_secs(5));
        assert_eq!(sleep_between((wall, mono), jitter), None);
        let backwards = (
            wall - Duration::from_secs(60),
            mono + Duration::from_secs(5),
        );
        assert_eq!(sleep_between((wall, mono), backwards), None);
    }

    #[test]
    fn clock_script_uses_utc_epoch_with_nanoseconds() {
        let now = SystemTime::UNIX_EPOCH + Duration::new(1_760_000_000, 5);
        assert_eq!(
            set_clock_script(now),
            "date -u -s @1760000000.000000005 >/dev/null\n"
        );
    }
}
