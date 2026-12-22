//! Each running account's network traffic, once a second (`instance.traffic`). The numbers
//! come from the counters the account's gateway keeps anyway (cm-netstack's `Traffic`), so the
//! path packets take gains nothing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_netstack::Traffic;
use cm_proto::{Event, InstanceState, TrafficSample};
use tokio::time::{Instant, MissedTickBehavior};

use crate::daemon::Daemon;

const PERIOD: Duration = Duration::from_secs(1);

/// Where an account is, as far as its traffic goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Not running, or stopping: the next run counts from here.
    Stopped,
    /// On its way up: the run counts from where the account was stopped.
    Starting,
    Running,
}

impl Phase {
    fn of(state: &InstanceState) -> Self {
        match state {
            InstanceState::Starting { .. } => Self::Starting,
            InstanceState::Running => Self::Running,
            InstanceState::Stopped
            | InstanceState::Stopping
            | InstanceState::Failed { .. }
            | InstanceState::Moving { .. }
            | InstanceState::Deleting => Self::Stopped,
        }
    }
}

struct Track {
    /// The counters when the current or next run began.
    start: Traffic,
    /// The counters at the previous tick, and when that was.
    last: Traffic,
    at: Instant,
    /// Samples were sent for this run, so its end gets a last one.
    is_running: bool,
}

/// Turns each second's counters into samples.
#[derive(Default)]
pub(crate) struct Tracker {
    accounts: HashMap<InstanceId, Track>,
}

impl Tracker {
    /// One tick over every account there is: what to send.
    pub(crate) fn tick(
        &mut self,
        now: Instant,
        accounts: impl IntoIterator<Item = (InstanceId, Phase, Traffic)>,
    ) -> Vec<TrafficSample> {
        let mut samples = Vec::new();
        let mut present = HashSet::new();
        for (id, phase, counters) in accounts {
            present.insert(id);
            let track = self.accounts.entry(id).or_insert(Track {
                start: Traffic::default(),
                last: counters,
                at: now,
                is_running: false,
            });
            if counters.up < track.last.up || counters.down < track.last.down {
                // Another gateway, counting from zero.
                track.start = Traffic::default();
                track.last = Traffic::default();
            }
            match phase {
                Phase::Running => {
                    let elapsed = now.saturating_duration_since(track.at);
                    samples.push(TrafficSample {
                        instance: id,
                        up: rate(counters.up - track.last.up, elapsed),
                        down: rate(counters.down - track.last.down, elapsed),
                        sent: counters.up.saturating_sub(track.start.up),
                        received: counters.down.saturating_sub(track.start.down),
                    });
                    track.is_running = true;
                }
                Phase::Starting | Phase::Stopped => {
                    if track.is_running {
                        samples.push(last_word(id, track.start, counters));
                        track.is_running = false;
                        track.start = counters;
                    }
                    if phase == Phase::Stopped {
                        track.start = counters;
                    }
                }
            }
            track.last = counters;
            track.at = now;
        }
        self.accounts.retain(|id, track| {
            let is_present = present.contains(id);
            if !is_present && track.is_running {
                samples.push(last_word(*id, track.start, track.last));
            }
            is_present
        });
        samples
    }
}

/// The sample that ends a run: nothing moving, and what the run exchanged in all.
fn last_word(instance: InstanceId, start: Traffic, end: Traffic) -> TrafficSample {
    TrafficSample {
        instance,
        up: 0,
        down: 0,
        sent: end.up.saturating_sub(start.up),
        received: end.down.saturating_sub(start.down),
    }
}

/// Bytes per second.
fn rate(bytes: u64, elapsed: Duration) -> u64 {
    let micros = elapsed.as_micros();
    if micros == 0 {
        return 0;
    }
    u64::try_from(u128::from(bytes) * 1_000_000 / micros).unwrap_or(u64::MAX)
}

/// Sends every running account's sample each second until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let weak = Arc::downgrade(daemon);
    let shutdown = daemon.shutdown.clone();
    tokio::spawn(async move {
        let mut tracker = Tracker::default();
        let mut ticks = tokio::time::interval(PERIOD);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                _ = ticks.tick() => {}
            }
            let Some(daemon) = weak.upgrade() else {
                return;
            };
            let now = Instant::now();
            let accounts =
                daemon
                    .instances
                    .all_with_ids()
                    .into_iter()
                    .filter_map(|(id, handle)| {
                        let traffic = handle.account()?.traffic();
                        Some((
                            id,
                            handle.with_status(|status| Phase::of(&status.state)),
                            traffic,
                        ))
                    });
            for sample in tracker.tick(now, accounts) {
                daemon.events.publish(Event::InstanceTraffic(sample));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(up: u64, down: u64) -> Traffic {
        Traffic { up, down }
    }

    fn sample(instance: InstanceId, up: u64, down: u64, sent: u64, received: u64) -> TrafficSample {
        TrafficSample {
            instance,
            up,
            down,
            sent,
            received,
        }
    }

    struct Clock(Instant);

    impl Clock {
        fn new() -> Self {
            Self(Instant::from_std(std::time::Instant::now()))
        }

        fn after(&mut self, millis: u64) -> Instant {
            self.0 += Duration::from_millis(millis);
            self.0
        }
    }

    #[test]
    fn rates_are_bytes_per_second_over_the_last_tick() {
        let id = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        let first = tracker.tick(clock.0, [(id, Phase::Running, bytes(0, 0))]);
        assert_eq!(first, [sample(id, 0, 0, 0, 0)]);
        let second = tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(1000, 5000))]);
        assert_eq!(second, [sample(id, 1000, 5000, 1000, 5000)]);
        // A late tick spreads the bytes over the time that really passed.
        let late = tracker.tick(clock.after(2000), [(id, Phase::Running, bytes(4000, 5000))]);
        assert_eq!(late, [sample(id, 1500, 0, 4000, 5000)]);
        let quick = tracker.tick(clock.after(500), [(id, Phase::Running, bytes(4100, 5000))]);
        assert_eq!(quick, [sample(id, 200, 0, 4100, 5000)]);
    }

    #[test]
    fn a_run_counts_from_where_the_account_was_stopped() {
        let id = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        // What earlier runs exchanged stays with them.
        assert!(
            tracker
                .tick(clock.0, [(id, Phase::Stopped, bytes(500, 900))])
                .is_empty()
        );
        let booting = tracker.tick(clock.after(1000), [(id, Phase::Starting, bytes(520, 950))]);
        assert!(booting.is_empty(), "only running accounts are reported");
        let running = tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(600, 1000))]);
        assert_eq!(running, [sample(id, 80, 50, 100, 100)]);
    }

    #[test]
    fn stopping_sends_one_last_sample_at_zero() {
        let id = InstanceId::generate();
        let other = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        tracker.tick(
            clock.0,
            [
                (id, Phase::Running, bytes(0, 0)),
                (other, Phase::Stopped, bytes(0, 0)),
            ],
        );
        tracker.tick(
            clock.after(1000),
            [
                (id, Phase::Running, bytes(10, 20)),
                (other, Phase::Stopped, bytes(0, 0)),
            ],
        );
        let stopping = tracker.tick(
            clock.after(1000),
            [
                (id, Phase::Stopped, bytes(15, 30)),
                (other, Phase::Stopped, bytes(0, 0)),
            ],
        );
        assert_eq!(stopping, [sample(id, 0, 0, 15, 30)]);
        let stopped = tracker.tick(
            clock.after(1000),
            [
                (id, Phase::Stopped, bytes(15, 30)),
                (other, Phase::Stopped, bytes(0, 0)),
            ],
        );
        assert!(stopped.is_empty());
    }

    #[test]
    fn a_restart_seen_only_as_starting_begins_a_new_count() {
        let id = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        tracker.tick(clock.0, [(id, Phase::Running, bytes(0, 0))]);
        tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(100, 100))]);
        let restarting = tracker.tick(clock.after(1000), [(id, Phase::Starting, bytes(120, 100))]);
        assert_eq!(restarting, [sample(id, 0, 0, 120, 100)]);
        let again = tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(130, 400))]);
        assert_eq!(again, [sample(id, 10, 300, 10, 300)]);
    }

    #[test]
    fn an_account_that_goes_away_gets_its_last_sample() {
        let id = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        tracker.tick(clock.0, [(id, Phase::Running, bytes(0, 0))]);
        tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(7, 9))]);
        let gone = tracker.tick(clock.after(1000), []);
        assert_eq!(gone, [sample(id, 0, 0, 7, 9)]);
        assert!(tracker.tick(clock.after(1000), []).is_empty());
    }

    #[test]
    fn a_new_gateway_counts_from_zero() {
        let id = InstanceId::generate();
        let mut clock = Clock::new();
        let mut tracker = Tracker::default();
        tracker.tick(clock.0, [(id, Phase::Running, bytes(1000, 1000))]);
        let reset = tracker.tick(clock.after(1000), [(id, Phase::Running, bytes(30, 40))]);
        assert_eq!(reset, [sample(id, 30, 40, 30, 40)]);
    }

    #[test]
    fn rates_never_divide_by_zero_or_overflow() {
        assert_eq!(rate(1000, Duration::ZERO), 0);
        assert_eq!(rate(1000, Duration::from_millis(250)), 4000);
        assert_eq!(rate(u64::MAX, Duration::from_micros(1)), u64::MAX);
    }
}
