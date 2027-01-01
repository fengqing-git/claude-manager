//! How a conversation's program ends: with the conversation, or before that to let the program
//! rest. One that is let go has its turn stopped first, by the engine, and then its program
//! ended with all that runs in it, for its keeper would go on with that. The keeper says when it
//! is through; one that does not in time is ended beside the host, which nobody waits for.

use std::time::Duration;

use cm_chat::agy::{AgyFact, AgyInput};
use cm_proto::WORKTREE_REMOVE_TIMEOUT;
use tokio::time::Instant;

use super::link::{Stage, Then};
use super::runner::AgyRunner;

/// How long a conversation that is let go may take to stop its turn, and its program then to end.
/// Together a little less than a host that is removed waits for them.
const STOP_WAIT: Duration = Duration::from_secs(2);
const LAST_WAIT: Duration = Duration::from_millis(3500);
/// How long a program may take to end that nobody waits for.
const END_WAIT: Duration = Duration::from_secs(8);
/// How long the keeper then has for what it was asked last: a little longer than whoever asked
/// waits for the answer.
const LAST_WORDS_WAIT: Duration = Duration::from_secs(WORKTREE_REMOVE_TIMEOUT.as_secs() + 5);

impl AgyRunner {
    /// Has the program end; [`Self::program_ended`] sees to what follows.
    pub(super) async fn end_program(&mut self, then: Then) {
        self.link.end_program(then);
        if self.link.has_way() {
            let wait = if self.is_closing { LAST_WAIT } else { END_WAIT };
            self.ending_until = Some(Instant::now() + wait);
        } else {
            self.program_ended().await;
        }
    }

    /// Nothing runs any more, or nobody waits for it here.
    pub(super) async fn program_ended(&mut self) {
        self.ending_until = None;
        match self.link.stage {
            Stage::Ending(Then::Again(cause)) => {
                self.link.is_down(Stage::Down);
                self.go_on(cause).await;
            }
            Stage::Ending(Then::Rest) => {
                self.end_what_is_left();
                self.link.is_down(Stage::Resting);
            }
            _ => {
                self.end_what_is_left();
                self.link.is_down(Stage::Down);
            }
        }
        if self.is_closing {
            self.let_go().await;
        }
    }

    /// What was waited for did not come in time.
    pub(super) async fn ending_overdue(&mut self) {
        tracing::warn!(host = %self.host.id, "what a conversation with Antigravity ran did not end in time");
        self.ending_until = None;
        if self.is_closing && !self.is_leaving {
            self.leave().await;
        } else {
            self.program_ended().await;
        }
    }

    /// The conversation is let go: its turn is stopped first.
    pub(super) async fn begin_closing(&mut self) {
        if self.is_closing || self.is_done {
            return;
        }
        self.is_closing = true;
        self.open_at = None;
        self.opening = None;
        if self.is_reached() && !self.gives_way {
            self.ending_until = Some(Instant::now() + STOP_WAIT);
            self.feed(AgyInput::Fact(AgyFact::Closing)).await;
        } else {
            self.leave().await;
        }
    }

    pub(super) async fn go_on_closing(&mut self) {
        let is_stopped = self.is_close_asked || self.conversation.is_ended();
        if is_stopped && !self.is_leaving {
            self.leave().await;
        }
    }

    /// The turn is over, or had its time: the program ends, and what was asked last is done.
    async fn leave(&mut self) {
        // Nobody may hear how a turn ends that goes on now.
        self.keep_saying().await;
        self.is_leaving = true;
        self.ending_until = None;
        let words = self.last_words.as_mut().map(std::mem::take);
        let words = words.unwrap_or_default();
        let is_asked = !words.is_empty();
        if self.link.is_wanted() {
            // It may wait for all that runs in the worktree to end.
            for line in words {
                self.link.write(line.into());
            }
            self.end_program(Then::Over).await;
        } else if self.link.is_ending() {
            for line in words {
                self.link.write(line.into());
            }
            self.link.stage = Stage::Ending(Then::Over);
            self.ending_until = Some(Instant::now() + LAST_WAIT);
        } else if is_asked {
            self.unasked = words;
            if self.link.is_joined() {
                self.say_unasked();
            } else {
                self.open_to_ask();
            }
        } else {
            self.let_go().await;
            return;
        }
        if is_asked && !self.is_done {
            self.ending_until = Some(Instant::now() + LAST_WORDS_WAIT);
        }
    }

    /// Nothing is left to stop, or no time.
    pub(super) async fn let_go(&mut self) {
        if self.is_done {
            return;
        }
        let is_host_leaving = self.tap.borrow().is_leaving;
        if is_host_leaving || self.last_words.is_some() {
            // Viewers hear that it ended before its host goes.
            self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
        }
        self.done();
    }

    /// The conversation is over, though it is still read: its host has nothing more to run.
    pub(super) async fn end_after_the_conversation(&mut self) {
        self.open_at = None;
        self.opening = None;
        if self.link.is_wanted() {
            if self.link.is_joined() && self.host.is_steady() {
                self.end_program(Then::Over).await;
            } else {
                self.program_ended().await;
            }
        }
        if !self.link.is_ending() {
            self.hold = None;
            self.seat = None;
        }
    }
}
