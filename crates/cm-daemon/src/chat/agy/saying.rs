//! What the model says is kept as it says it: a daemon that is killed keeps nothing any more, and
//! `agy` tells nothing of a step that did not come to its end.

use std::time::Duration;

use cm_chat::agy::AgySaid;
use tokio::time::Instant;

use super::runner::AgyRunner;

/// So much of it may be lost.
const EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Saying {
    /// More was heard, and is kept then.
    pub(super) keep_at: Option<Instant>,
    /// What was kept last.
    kept: Option<AgySaid>,
}

impl AgyRunner {
    pub(super) fn note_saying(&mut self) {
        if self.saying.keep_at.is_none() && self.conversation.is_saying() {
            self.saying.keep_at = Some(Instant::now() + EVERY);
        }
    }

    pub(super) async fn keep_saying(&mut self) {
        self.saying.keep_at = None;
        let Some(said) = self.conversation.unfinished() else {
            return;
        };
        if self.saying.kept.as_ref() != Some(&said) {
            self.kept.saying(said.clone()).await;
            self.saying.kept = Some(said);
        }
    }
}
