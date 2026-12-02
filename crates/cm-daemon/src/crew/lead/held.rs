//! The person's stop: whatever wakes a goal waits from then on. A goal stopped in the middle of a
//! turn, or while it is idle, would otherwise go on by itself a moment later, for the next task
//! that is done. Its news waits until the person says something in it or to it, opens it anew or
//! starts something in it; the goal says that news waits. Kept on disk, so a daemon that starts
//! again keeps to it.

use super::{Leads, lock};
use crate::crew::lead_port::LeadUpdate;

impl Leads {
    /// The person stopped `goal`.
    pub(super) async fn hold_news(&self, goal: &str) {
        if self.guard.hold(goal) {
            tracing::info!(goal, "the person stopped a goal; its news waits for them");
            self.change_pending(goal, |pending| pending.is_held = true)
                .await;
        }
        self.tell_news_waits(goal).await;
    }

    /// The person said something, opened `goal` or started something in it.
    pub(super) async fn let_news(&self, goal: &str) {
        self.guard.reset(goal);
        if self.guard.release(goal) {
            self.change_pending(goal, |pending| pending.is_held = false)
                .await;
            self.tell_news_waits(goal).await;
        }
    }

    /// The goal says whether news waits for the person; told only when that changed.
    pub(super) async fn tell_news_waits(&self, goal: &str) {
        let waits = self.guard.is_held(goal) && self.core.news(goal).is_some_and(|news| news.wakes);
        {
            let mut told = lock(&self.told_news);
            let is_new = if waits {
                told.insert(goal.to_owned())
            } else {
                told.remove(goal)
            };
            if !is_new {
                return;
            }
        }
        let update = LeadUpdate {
            news_waits: Some(waits),
            ..LeadUpdate::default()
        };
        self.update(goal, update).await;
    }
}
