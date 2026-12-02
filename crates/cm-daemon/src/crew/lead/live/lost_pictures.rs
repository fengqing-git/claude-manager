//! Pictures of a message that do not attach in Claude Code's box. The conversation keeps trying,
//! and holds up everything behind it; after a while the words go alone and say what is missing.

use std::time::Duration;

use cm_proto::chat::QueuedMessage;
use tokio::time::Instant;

use super::super::pending::What;
use super::super::sending::{LEAD_KEY, key};
use super::Follow;

/// How long pictures that do not attach are tried again.
const TRIED_FOR: Duration = Duration::from_secs(8);

impl Follow<'_> {
    pub(super) async fn look_at_pictures(&mut self, queue: &[QueuedMessage]) {
        let Some(head) = queue
            .iter()
            .find(|entry| entry.is_failed && !entry.images.is_empty())
        else {
            return;
        };
        let Some(at) = self.sent.iter().position(|sent| sent.key == head.key) else {
            return;
        };
        let is_refused = std::mem::take(&mut self.is_picture_refused);
        if self.sent[at].failed_at.is_none() && !is_refused {
            // Something else holds the box.
            return;
        }
        let now = Instant::now();
        let failed_at = *self.sent[at].failed_at.get_or_insert(now);
        if now.duration_since(failed_at) < TRIED_FOR {
            return;
        }
        let Some(what) = self.sent[at].kept().cloned() else {
            return;
        };
        self.go_without(at, what).await;
    }

    async fn go_without(&mut self, at: usize, what: What) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        let sent = self.sent[at].key.clone();
        let is_out = daemon
            .chat
            .unqueue_as_daemon(&self.started.live, key(LEAD_KEY), sent)
            .await
            .is_ok();
        if !is_out {
            // On its way in again: another try.
            return;
        }
        self.sent.remove(at);
        tracing::info!(
            goal = self.slot.goal,
            "a message's pictures did not attach; its words go alone"
        );
        self.leads
            .change_pending(&self.slot.goal, move |pending| pending.lose_pictures(&what))
            .await;
        self.deliver().await;
    }
}
