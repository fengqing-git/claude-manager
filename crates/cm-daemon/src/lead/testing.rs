//! Hooks for tests of the `fake` build (`crate::testing`): the goals' timing, and news a test
//! hands them in place of the tasks' notifications, which only tasks the scheduler ran give.

use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::{Event, TeamNotification};

use super::{Leads, Timing, lock};
use crate::daemon::Daemon;

#[derive(Default)]
pub(crate) struct TestNews(Mutex<Vec<TeamNotification>>);

impl TestNews {
    pub(super) fn waiting(&self) -> Vec<TeamNotification> {
        lock(&self.0).clone()
    }

    pub(super) fn taken(&self, ids: &[u64]) {
        lock(&self.0).retain(|note| !ids.contains(&note.id));
    }
}

impl Leads {
    /// Goals go idle after `timing.idle`, and are looked over every `timing.tick`.
    pub(crate) fn set_timing(&self, timing: Timing) {
        *self.timing.write().unwrap_or_else(PoisonError::into_inner) = timing;
    }

    pub(super) fn test_news(&self) -> Option<Arc<TestNews>> {
        lock(&self.test_news).clone()
    }

    /// From now on the goals' news is what tests hand them; `note` waits with the rest, and
    /// every client is told, as a task's notification would be.
    pub(crate) fn give_news(&self, daemon: &Daemon, note: TeamNotification) {
        let news = Arc::clone(lock(&self.test_news).get_or_insert_with(Arc::default));
        lock(&news.0).push(note);
        daemon
            .events
            .publish(Event::TeamNotifications(news.waiting()));
    }

    /// The test news still waiting.
    pub(crate) fn news_left(&self) -> Vec<TeamNotification> {
        self.test_news()
            .map(|news| news.waiting())
            .unwrap_or_default()
    }
}
