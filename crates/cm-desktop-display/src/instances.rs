//! Main processes of the app left behind by a restart. After "Clear Cache and Restart" the
//! old main process stays alive next to the new one with no window; once a newer instance
//! shows a window and the older one has shown none for a while, the older one is stopped.

use std::time::{Duration, Instant};

pub(crate) const LINGER: Duration = Duration::from_secs(10);
/// From SIGTERM to SIGKILL.
pub(crate) const TERM_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Instance {
    pub pid: i32,
    /// When it started, in any increasing unit (`/proc` start ticks).
    pub started: u64,
    /// `None` while it shows a window.
    pub windowless_since: Option<Instant>,
}

/// Instances older than the newest one showing a window that have shown none for `linger`.
pub(crate) fn stale(instances: &[Instance], now: Instant, linger: Duration) -> Vec<i32> {
    let Some(newest) = instances
        .iter()
        .filter(|instance| instance.windowless_since.is_none())
        .map(|instance| instance.started)
        .max()
    else {
        return Vec::new();
    };
    instances
        .iter()
        .filter(|instance| instance.started < newest)
        .filter(|instance| {
            instance
                .windowless_since
                .is_some_and(|since| now.saturating_duration_since(since) >= linger)
        })
        .map(|instance| instance.pid)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instance(pid: i32, started: u64, windowless_since: Option<Instant>) -> Instance {
        Instance {
            pid,
            started,
            windowless_since,
        }
    }

    #[test]
    fn stops_an_old_instance_once_the_new_one_shows_a_window() {
        let start = Instant::now();
        let instances = [instance(10, 100, Some(start)), instance(20, 200, None)];
        assert!(stale(&instances, start + Duration::from_secs(9), LINGER).is_empty());
        assert_eq!(stale(&instances, start + LINGER, LINGER), vec![10]);
    }

    #[test]
    fn leaves_a_newer_windowless_launch_alone() {
        // A second launch that hands over to the running app and exits.
        let start = Instant::now();
        let instances = [instance(10, 100, None), instance(20, 200, Some(start))];
        assert!(stale(&instances, start + LINGER * 3, LINGER).is_empty());
    }

    #[test]
    fn does_nothing_while_no_instance_shows_a_window() {
        let start = Instant::now();
        let instances = [
            instance(10, 100, Some(start)),
            instance(20, 200, Some(start)),
        ];
        assert!(stale(&instances, start + LINGER * 3, LINGER).is_empty());
    }

    #[test]
    fn keeps_an_older_instance_that_still_shows_a_window() {
        let start = Instant::now();
        let instances = [instance(10, 100, None), instance(20, 200, None)];
        assert!(stale(&instances, start + LINGER * 3, LINGER).is_empty());
    }
}
