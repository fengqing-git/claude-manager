//! At most four progress events a second; a change of state always goes out at once.

use std::mem::{Discriminant, discriminant};
use std::time::{Duration, Instant};

use cm_proto::ComponentState;

const INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Default)]
pub(crate) struct Throttle {
    last: Option<(Instant, Discriminant<ComponentState>)>,
}

impl Throttle {
    /// Whether an event about `state` may go out at `now`; if so, it counts as sent.
    pub(crate) fn allows(&mut self, state: &ComponentState, now: Instant) -> bool {
        let kind = discriminant(state);
        let is_allowed = match self.last {
            Some((sent, last_kind)) => {
                last_kind != kind || now.saturating_duration_since(sent) >= INTERVAL
            }
            None => true,
        };
        if is_allowed {
            self.last = Some((now, kind));
        }
        is_allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn downloading(percent: u8) -> ComponentState {
        ComponentState::Downloading {
            percent: Some(percent),
            received_mib: u32::from(percent),
            total_mib: Some(100),
        }
    }

    #[test]
    fn progress_is_limited_but_state_changes_are_not() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        assert!(throttle.allows(&ComponentState::Resolving, start));
        assert!(throttle.allows(&downloading(1), start));
        let sent = (1..=100u8)
            .filter(|percent| {
                let at = start + Duration::from_millis(u64::from(*percent) * 10);
                throttle.allows(&downloading(*percent), at)
            })
            .count();
        // One second of updates every 10 ms: four of them.
        assert_eq!(sent, 4);
        let later = start + Duration::from_millis(1_005);
        assert!(throttle.allows(&ComponentState::Installed, later));
    }
}
