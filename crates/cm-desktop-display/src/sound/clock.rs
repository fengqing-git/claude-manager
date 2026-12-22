//! The speaker's clock: 48 000 frames a second of real time, counted since the session began,
//! also while nothing plays.

use std::time::{Duration, Instant};

use cm_desktop_wire::SOUND_RATE;

use super::BLOCK_FRAMES;

/// Further behind than this, the blocks missed are gone, as at a speaker that ran dry.
const MAX_BEHIND: Duration = Duration::from_millis(60);

#[derive(Debug)]
pub(super) struct Clock {
    epoch: Instant,
    /// The first frame not mixed yet.
    next: u64,
    is_running: bool,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Self {
            epoch: now,
            next: 0,
            is_running: false,
        }
    }

    /// The frame that belongs to `now`.
    fn frame_at(&self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.epoch);
        frames_in(elapsed)
    }

    fn time_of(&self, frame: u64) -> Instant {
        self.epoch + time_of_frames(frame)
    }

    pub fn is_running(&self) -> bool {
        self.is_running
    }

    /// Goes on now, or once the last block has been played if it still is.
    pub fn start(&mut self, now: Instant) {
        if !self.is_running {
            self.is_running = true;
            self.next = self.next.max(self.frame_at(now));
        }
    }

    pub fn rest(&mut self) {
        self.is_running = false;
    }

    /// When the next block is to be mixed; never while the speaker rests.
    pub fn due(&self) -> Option<Instant> {
        self.is_running.then(|| self.time_of(self.next))
    }

    /// The first frame of a block that is due by `now`, which then counts as mixed.
    pub fn take(&mut self, now: Instant) -> Option<u64> {
        let due = self.due().filter(|due| *due <= now)?;
        if now.duration_since(due) > MAX_BEHIND {
            self.next = self.frame_at(now);
        }
        let first = self.next;
        self.next += BLOCK_FRAMES as u64;
        Some(first)
    }

    /// How long until all that was mixed has been played.
    pub fn ahead(&self, now: Instant) -> Duration {
        self.time_of(self.next).saturating_duration_since(now)
    }
}

pub(super) fn frames_in(time: Duration) -> u64 {
    u64::try_from(time.as_nanos() * u128::from(SOUND_RATE) / 1_000_000_000).unwrap_or(u64::MAX)
}

pub(super) fn time_of_frames(frames: u64) -> Duration {
    let rate = u64::from(SOUND_RATE);
    Duration::from_secs(frames / rate)
        + Duration::from_nanos((frames % rate * 1_000_000_000).div_ceil(rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK_TIME: Duration = Duration::from_millis(20);

    #[test]
    fn blocks_follow_each_other_at_the_rate_of_real_time() {
        let start = Instant::now();
        let mut clock = Clock::new(start);
        assert_eq!(clock.take(start), None);
        let begun = start + Duration::from_millis(1500);
        clock.start(begun);
        assert_eq!(clock.take(begun), Some(72_000));
        assert_eq!(clock.take(begun), None);
        assert_eq!(clock.due(), Some(begun + BLOCK_TIME));
        for block in 1..200u32 {
            let now = begun + BLOCK_TIME * block;
            assert_eq!(clock.take(now), Some(72_000 + u64::from(block) * 960));
            assert_eq!(clock.take(now), None, "only one block is due at a time");
        }
    }

    #[test]
    fn a_late_thread_catches_up_and_a_very_late_one_skips() {
        let start = Instant::now();
        let mut clock = Clock::new(start);
        clock.start(start);
        assert_eq!(clock.take(start), Some(0));
        let late = start + Duration::from_millis(45);
        assert_eq!(clock.take(late), Some(960));
        assert_eq!(clock.take(late), Some(1920));
        assert_eq!(clock.take(late), None);
        let very_late = start + Duration::from_millis(1000);
        assert_eq!(clock.take(very_late), Some(48_000));
        assert_eq!(clock.take(very_late), None);
    }

    #[test]
    fn frames_and_times_agree() {
        for frame in [0, 1, 47_999, 48_000, 48_001, 5_000_000_007] {
            assert_eq!(frames_in(time_of_frames(frame)), frame);
        }
    }

    #[test]
    fn it_runs_on_through_rests() {
        let start = Instant::now();
        let mut clock = Clock::new(start);
        clock.start(start);
        clock.take(start);
        clock.rest();
        assert_eq!(clock.due(), None);
        // Again before the last block is over: after it, never over it.
        clock.start(start + Duration::from_millis(5));
        assert_eq!(clock.due(), Some(start + BLOCK_TIME));
        clock.rest();
        let later = start + Duration::from_secs(10);
        clock.start(later);
        assert_eq!(clock.take(later), Some(480_000));
        assert_eq!(clock.ahead(later), BLOCK_TIME);
    }
}
