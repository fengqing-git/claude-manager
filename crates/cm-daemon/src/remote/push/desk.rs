//! Whether the person sits at the computer looking at a conversation (remote.md, 已決定 3B): a
//! window of the app shows it (a tab's or the list preview's `chat.watch`, which the chat service
//! counts), and the keyboard or mouse moved within [`AWAY_AFTER`] as the system counts it. Then
//! no phone hears that a turn finished or failed; a conversation that needs the person reaches
//! the phones all the same (decided 2026-11-23).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_chat_proto::ChatRef;

use super::Desk;
use crate::chat::ChatService;

/// Without input for this long, the person is away from the computer.
pub(crate) const AWAY_AFTER: Duration = Duration::from_secs(2 * 60);

/// Where the time since the last keyboard or mouse input comes from.
pub(crate) enum DeskInput {
    /// The system's own count (`cm_platform::since_last_input`).
    System,
    /// The simulated runtime's: nobody touched the computer until a test says so.
    Simulated(Mutex<Option<Instant>>),
}

impl DeskInput {
    fn since_input(&self) -> Option<Duration> {
        match self {
            Self::System => cm_platform::since_last_input(),
            Self::Simulated(last) => last
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .map(|at| at.elapsed()),
        }
    }

    /// The simulated person touches the computer now (`None`: walks away). Nothing for the
    /// system's count.
    #[cfg_attr(
        not(all(feature = "fake", unix)),
        allow(dead_code, reason = "tests of the fake build use it")
    )]
    pub(crate) fn simulate(&self, at: Option<Instant>) {
        if let Self::Simulated(last) = self {
            *last.lock().unwrap_or_else(PoisonError::into_inner) = at;
        }
    }
}

pub(crate) struct AtDesk {
    pub(crate) chats: Arc<ChatService>,
    pub(crate) input: Arc<DeskInput>,
}

impl Desk for AtDesk {
    fn is_watching(&self, chat: &ChatRef) -> bool {
        self.chats.is_on_desktop(chat) && is_present(self.input.since_input())
    }
}

/// Whether input `since` ago means someone is there; unknown means nobody is.
fn is_present(since: Option<Duration>) -> bool {
    since.is_some_and(|since| since < AWAY_AFTER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_who_touched_it_within_two_minutes_is_there() {
        assert!(is_present(Some(Duration::from_secs(5))));
        assert!(!is_present(Some(AWAY_AFTER)));
        assert!(
            !is_present(None),
            "a system that does not say: nobody is there"
        );
        let simulated = DeskInput::Simulated(Mutex::new(None));
        assert_eq!(simulated.since_input(), None);
        simulated.simulate(Some(Instant::now()));
        assert!(is_present(simulated.since_input()));
        simulated.simulate(Instant::now().checked_sub(AWAY_AFTER + Duration::from_secs(1)));
        assert!(!is_present(simulated.since_input()));
    }
}
