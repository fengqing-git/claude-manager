use std::time::{Duration, Instant};

const MAX_DRAIN_TIME: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct ExitDrain {
    exit: Option<(u32, Instant)>,
}

impl ExitDrain {
    pub(crate) fn observe(&mut self, code: u32, now: Instant) {
        self.exit.get_or_insert((code, now + MAX_DRAIN_TIME));
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.exit.map(|(_, deadline)| deadline)
    }

    pub(crate) fn complete(
        &self,
        stdout_closed: bool,
        stderr_closed: bool,
        now: Instant,
    ) -> Option<u32> {
        self.exit
            .filter(|(_, deadline)| (stdout_closed && stderr_closed) || now >= *deadline)
            .map(|(code, _)| code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_output_streams_must_close_after_an_exit_is_observed() {
        let mut drain = ExitDrain::default();
        let now = Instant::now();
        assert_eq!(drain.complete(true, true, now), None);
        assert_eq!(drain.deadline(), None);
        drain.observe(1, now);
        assert_eq!(drain.complete(false, false, now), None);
        assert_eq!(drain.complete(true, false, now), None);
        assert_eq!(drain.complete(false, true, now), None);
        assert_eq!(drain.complete(true, true, now), Some(1));
    }

    #[test]
    fn open_descendant_pipes_cannot_delay_exit_beyond_the_deadline() {
        let mut drain = ExitDrain::default();
        let now = Instant::now();
        drain.observe(0xc000_000d, now);
        let deadline = now + MAX_DRAIN_TIME;
        assert_eq!(drain.deadline(), Some(deadline));
        assert_eq!(
            drain.complete(false, false, deadline - Duration::from_nanos(1)),
            None
        );
        assert_eq!(drain.complete(false, false, deadline), Some(0xc000_000d));
    }

    #[test]
    fn later_observations_do_not_replace_the_exit_code_or_extend_the_deadline() {
        let mut drain = ExitDrain::default();
        let now = Instant::now();
        drain.observe(0, now);
        drain.observe(1, now + Duration::from_millis(900));
        assert_eq!(drain.deadline(), Some(now + MAX_DRAIN_TIME));
        assert_eq!(drain.complete(true, true, now), Some(0));
        assert_eq!(drain.complete(false, false, now + MAX_DRAIN_TIME), Some(0));
    }
}
