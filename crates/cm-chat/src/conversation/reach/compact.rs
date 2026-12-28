//! The CLI compacts the conversation: by itself during a turn, which goes on after it, or for a
//! `/compact`, which is no turn. That one is work all the same: what is sent meanwhile waits for
//! it, and Esc stops it, as the plugin stops turns only.

use cm_chat_proto::Timestamp;

use super::super::timers::Purpose;
use super::super::{Conversation, Request};
use super::Reach;

const ESCAPE: &str = "\u{1b}";
/// How long after Esc the CLI may take to say that the compaction is over.
const STOP_WAIT_MS: u64 = 3_000;

impl Reach {
    pub(in crate::conversation) fn compacting_since(&self) -> Option<Timestamp> {
        self.compacting_since
    }
}

impl Conversation {
    /// Whether the CLI compacts the conversation now.
    pub fn is_compacting(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.is_compacting(),
            None => self.reach.compacting_since.is_some(),
        }
    }

    pub(in crate::conversation) fn on_compact(&mut self, is_on: bool) {
        if !is_on {
            self.compaction_told_over();
        } else if self.reach.compacting_since.is_none() {
            self.reach.compacting_since = Some(self.now);
            self.delivery.commands_ran();
            self.desktop_revision += 1;
        }
    }

    /// The CLI said so, in one way or another: what waited for it goes next.
    pub(in crate::conversation) fn compaction_told_over(&mut self) {
        if self.compaction_over() {
            self.settle_anew();
            self.pump();
        }
    }

    /// Whether there was one.
    pub(in crate::conversation) fn compaction_over(&mut self) -> bool {
        if self.reach.compacting_since.take().is_none() {
            return false;
        }
        self.reach.is_compaction_stopped = false;
        self.timers.cancel(Purpose::Compaction);
        // The next step reads what waits: the turn has its whole time for that again.
        for handed in &mut self.reach.handed {
            handed.at = self.now;
        }
        self.desktop_revision += 1;
        true
    }

    /// Whether it compacts with no turn under way.
    pub(in crate::conversation) fn is_compacting_alone(&self) -> bool {
        self.reach.compacting_since.is_some() && !self.turn.is_running
    }

    /// Esc, once: a second would do something else in a CLI that is done. Whether there was
    /// anything to stop.
    pub(in crate::conversation) fn stop_compaction(&mut self) -> bool {
        if !self.is_compacting_alone() {
            return false;
        }
        if !std::mem::replace(&mut self.reach.is_compaction_stopped, true) {
            self.request(Request::Type(ESCAPE.to_owned()));
            self.delivery.expect_command_back("/compact");
            self.start_timer(Purpose::Compaction, STOP_WAIT_MS);
        }
        true
    }
}
